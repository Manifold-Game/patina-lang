//! Client code [P6; rung 14]: a mod's one `ClientFrame` system, the shapes client
//! code draws into the frame, and a model's drawn sockets.
//!
//! - **One system per mod** ([`FRAME_FN`], declared as [`SYSTEM_FRAME`] in the
//!   declarations' `client` manifest): for each client component with an
//!   `on frame`, in source order, for each entity in the client's world carrying the
//!   component's part (and the synced part of each component it needs), the handler
//!   with the entity's frames opened (nothing is written back: client code changes
//!   nothing the frames hold). One `world-overlay.draw-frame` call at the end carries
//!   every shape: a mod's second call in a frame would replace its first (D1).
//! - **A fault in one entity's `on frame`** is a problem in this machine's script
//!   log, with its line and the entity (`diagnostics.report`, E8), ends that
//!   entity's run, drops the shapes it added and leaves its vars as they were; the
//!   other entities draw (answer 11). Its code returns instead of trapping
//!   ([`ClientState::faulted`]). So does a function it shares with the server (a
//!   struct's or an extended type's that only computes), through a copy of it made
//!   for client code when it can fault ([`client_faults`]).
//! - **A need's `sync(owner)` var** is on its owner's machine only (the engine sends
//!   a `--owner` part to the client controlling the entity). A read of one asks the
//!   run's record of the part (`Glue::owners_fn`): on a machine without it the run
//!   is marked faulted with nothing reported, as `me` marks it before there is one,
//!   so that entity's run ends, its shapes are dropped and its vars left as they
//!   were (the owner's rule, 2026-11-24).
//! - **Shapes** are encoded as the engine's `FrameShape` (postcard), each kind's
//!   encoder only when the mod draws that kind, into one buffer a frame takes from
//!   the call's heap on its first shape. At most [`MOST_SHAPES`] a frame (the
//!   engine's budget): the ones past it are left out, so a crowd draws its first
//!   2,048 rather than none. A shape with a value that is not finite is left out
//!   (the engine would refuse the frame's call whole).
//! - **`entity.socket(@base:hand_r)`** written as a `draw.` call's end is that
//!   socket (`FramePoint::Socket`: the entity and the key's name, `hand_r`), which
//!   the engine finds against the pose it draws: no call here. Used as a value, it
//!   is `model-pose.frame-of` of the pose drawn this frame, the root's place when the
//!   model has no such socket, and the origin when the entity is not drawn.
//! - **`dt`** is `manifold:frame_clock`'s `dt_secs`, read once a frame when a
//!   handler takes it.

use patina_host::schema::Payload;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, MemTy, Module, Operand, UnOp, ValTy,
};
use patina_sema::HandlerSig;

use crate::glue::{Frame, Glue};

/// The client frame system's declared name.
pub const SYSTEM_FRAME: &str = "patina_frame";
/// Its function.
pub const FRAME_FN: &str = "patina.sys.frame";
/// `patina.draw.rope(from x y z, to x y z, sag)`.
pub const ROPE: &str = "patina.draw.rope";
/// `patina.draw.line(from x y z, to x y z)`.
pub const LINE: &str = "patina.draw.line";
/// `patina.draw.ring(at x y z, normal x y z, radius)`.
pub const RING: &str = "patina.draw.ring";
/// `patina.draw.box(at x y z, size x y z, style…)`: a box's edges [tier 1].
pub const BOX: &str = "patina.draw.box";
/// A box's bytes but its style: kind, two corners (`[f64; 3]`), the turn
/// (`[f32; 4]`).
pub(crate) const BOX_BYTES: i32 = 1 + 24 + 24 + 16;
/// `patina.draw.marker(at x y z, colour…, size, width…, on_top)`: three lines through
/// a place, one along each axis [tier 1].
pub const MARKER: &str = "patina.draw.marker";
/// A line's bytes but its style: kind, `At(from)`, `At(to)`.
pub(crate) const LINE_BYTES: i32 = 1 + 25 + 25;
/// `patina.client.socket(entity, key, len) -> x y z`.
pub const SOCKET: &str = "patina.client.socket";
/// `entity.position` in client code [D2]: where the entity is drawn this frame.
pub const DRAWN: &str = "patina.client.drawn";
/// `world.carrier`, `realm.carrier` and `experience.carrier` in client code [D3]: the
/// carrier of this machine's world, realm or experience.
pub const CARRIER: &str = "patina.client.carrier";
/// The engine's marker on a carrier, and the case of its scope its bytes begin with.
const SCOPE_CARRIER: &str = "manifold:scope-carrier";
pub const SCOPE_WORLD: i32 = 0;
pub const SCOPE_REALM: i32 = 1;
pub const SCOPE_EXPERIENCE: i32 = 2;
/// `patina.draw.text.<a|s>[:name](words, len, at…, colour…, size, on_top)`: a label
/// [items-screens-1].
pub const TEXT: &str = "patina.draw.text";
/// `patina.client.colour(case, r, g, b, alpha) -> rgba`: a `Colour`'s sRGB bytes,
/// packed little-endian (red first) [items-screens-1].
pub const COLOUR: &str = "patina.client.colour";
/// `patina.client.shake(strength, for, rate?, at?, within?)`: `camera.add-shake`.
pub const SHAKE: &str = "patina.client.shake";
/// `patina.client.particles(entity, id, key, len, x, y, z, facing?, scale?)`:
/// `local-cues.play-fx`.
pub const PARTICLES: &str = "patina.client.particles";
/// `patina.client.cue(entity, id, key, len, x, y, z)`: `local-cues.play-sound` at
/// the place, this machine only: client code's `play_cue` [items-screens-1].
pub const CUE: &str = "patina.client.cue";
/// `patina.client.stop_cue(cue)`: `local-cues.stop` of a cue client code kept
/// [P6; tags-and-cues].
pub const STOP_CUE: &str = "patina.client.stop_cue";
/// The most bytes of words a label carries: a longer one is left out.
pub const MOST_WORDS: i32 = 256;
/// The most labels a frame takes (the engine's `MAX_FRAME_LABELS`): the ones past
/// it are left out.
pub const MOST_LABELS: i32 = 128;
/// The values a shape's style passes when a call names one: the colour's case, its
/// red, green and blue, its alpha; whether a width is given, the width; on top.
pub(crate) const STYLE_VALUES: usize = 8;
/// `Colour`'s named cases' sRGB, in the prelude's order; `rgb` is the next case.
const NAMED: [[u8; 3]; 12] = [
    [0xc8, 0x9b, 0x5a], // brass: the rope's
    [0xff, 0xff, 0xff], // white
    [0x00, 0x00, 0x00], // black
    [0x80, 0x80, 0x80], // grey
    [0xe0, 0x40, 0x40], // red
    [0xf0, 0x90, 0x30], // orange
    [0xf0, 0xd8, 0x40], // yellow
    [0x50, 0xc8, 0x50], // green
    [0x40, 0xd0, 0xe0], // cyan
    [0x40, 0x80, 0xf0], // blue
    [0xa0, 0x60, 0xe0], // purple
    [0xf0, 0x80, 0xc0], // pink
];
/// `patina.client.me() -> (peer, high, low, body, body id)`: the player at this
/// machine, from `manifold:local_player`.
pub const ME: &str = "patina.client.me";
/// `camera.position`, `forward`, `up` and `fov`: this machine's camera this frame,
/// from `manifold:camera_view` [P6; reach-1].
pub const CAMERA_POSITION: &str = "patina.client.camera.position";
pub const CAMERA_FORWARD: &str = "patina.client.camera.forward";
pub const CAMERA_UP: &str = "patina.client.camera.up";
pub const CAMERA_FOV: &str = "patina.client.camera.fov";
/// Every camera function, as each member's.
/// `camera.mode`: the varint after the view's fixed fields, the `CameraMode`'s case
/// [tier 1].
pub const CAMERA_MODE: &str = "patina.client.camera.mode";
pub const CAMERA_FNS: [&str; 5] = [
    CAMERA_POSITION,
    CAMERA_FORWARD,
    CAMERA_UP,
    CAMERA_FOV,
    CAMERA_MODE,
];
/// `camera.set_mode(mode)`: `camera.request-camera-mode`, `(mode, site, subject)`
/// [tier 1].
pub const CAMERA_SET_MODE: &str = "patina.client.camera.set_mode";
/// `camera.move_to(place, yaw:, pitch:, fov:, over:)`: `camera.request-camera-pose`,
/// `(x, y, z, yaw given, yaw, pitch given, pitch, fov given, fov, over, site,
/// subject)` [tier 1]; an angle not given is the camera's own, from [`CAMERA_FORWARD`].
pub const CAMERA_MOVE_TO: &str = "patina.client.camera.move_to";
/// `camera.set_fly_speed(speed)`: `camera.set-spectator-speed`, `(speed, site,
/// subject)` [tier 1].
pub const CAMERA_FLY_SPEED: &str = "patina.client.camera.fly_speed";
/// Every camera control function.
pub const CAMERA_CONTROL_FNS: [&str; 3] = [CAMERA_SET_MODE, CAMERA_MOVE_TO, CAMERA_FLY_SPEED];
/// `camera.trace(toward:, within:, hits:)`: `world-overlay.raycast` from the camera's
/// eye, `(dx, dy, dz, within, hits) -> Hit?` [tier 1].
pub const CAMERA_TRACE: &str = "patina.client.camera.trace";
/// `pointer.entity(within:)`: `world-overlay.raycast` along the pointer's ray,
/// entities included, `(within) -> Entity?` [tier 1].
pub const POINTER_ENTITY: &str = "patina.client.pointer.entity";
/// Every ray function: each reads the camera or the pointer, and ends the run as
/// they do before there is one.
pub const RAY_FNS: [&str; 2] = [CAMERA_TRACE, POINTER_ENTITY];
/// `me.input.enter(@ctx)`: `input.push-context` of the context's key, given its site
/// and the run's entity after it, `(key, len, site, subject)` [tier 1].
pub const INPUT_ENTER: &str = "patina.client.input.enter";
/// `me.input.leave(@ctx)`: `input.pop-context`, `(key, len)` [tier 1].
pub const INPUT_LEAVE: &str = "patina.client.input.leave";
/// `me.input.in(@ctx)`: `input.context-active`, `(key, len) -> bool` [tier 1].
pub const INPUT_ACTIVE: &str = "patina.client.input.active";
/// Every input context function.
pub const INPUT_CONTEXT_FNS: [&str; 3] = [INPUT_ENTER, INPUT_LEAVE, INPUT_ACTIVE];
/// `me.rumble(low:, high:, for:)`: `input.play-haptic` of a rumble, `(low, high,
/// seconds)` [tier 1].
pub const RUMBLE: &str = "patina.client.rumble";
/// `(player's five, text, len, level)`: a notice on this machine's screen
/// [TIER-2 A3].
pub const NOTIFY: &str = "patina.client.notify";
/// `report_refused(what, len, key, len, how, len, words, len, site, subject)`: the
/// four texts joined, reported with the call's line and entity
/// (`diagnostics.report`, as a client fault is): the engine's refusal of a client
/// call [tier 1].
pub const REPORT_REFUSED: &str = "patina.client.report_refused";
/// Client calls that report the engine's refusal ([`REPORT_REFUSED`]), mark the run
/// faulted and return: the calling client code returns after them, as after a
/// fault ([`client_faults`]).
pub const REFUSING_FNS: [&str; 4] = [
    INPUT_ENTER,
    CAMERA_SET_MODE,
    CAMERA_MOVE_TO,
    CAMERA_FLY_SPEED,
];
/// `pointer`'s members: this machine's pointer this tick, from
/// `manifold:pointer_view` [P6; tier 1]. `free` and `over_view` give a bit; `origin`
/// and `direction` three `f64`s; `on_ground(height)`, `block` and `face` whether
/// there is one, then its three values.
pub const POINTER_FREE: &str = "patina.client.pointer.free";
pub const POINTER_OVER_VIEW: &str = "patina.client.pointer.over_view";
pub const POINTER_ORIGIN: &str = "patina.client.pointer.origin";
pub const POINTER_DIRECTION: &str = "patina.client.pointer.direction";
pub const POINTER_ON_GROUND: &str = "patina.client.pointer.on_ground";
pub const POINTER_BLOCK: &str = "patina.client.pointer.block";
pub const POINTER_FACE: &str = "patina.client.pointer.face";
/// Every pointer function, as each member's.
pub const POINTER_FNS: [&str; 7] = [
    POINTER_FREE,
    POINTER_OVER_VIEW,
    POINTER_ORIGIN,
    POINTER_DIRECTION,
    POINTER_ON_GROUND,
    POINTER_BLOCK,
    POINTER_FACE,
];
/// `crosshair`'s members: the block under the crosshair this frame, from
/// `manifold:cursor_target_view` [reach: the engine's `0d694b25df`]. Each gives
/// whether there is one, then its place's three values.
pub const CROSSHAIR_BLOCK: &str = "patina.client.crosshair.block";
pub const CROSSHAIR_PLACE: &str = "patina.client.crosshair.place";
/// Every crosshair function, as each member's.
pub const CROSSHAIR_FNS: [&str; 2] = [CROSSHAIR_BLOCK, CROSSHAIR_PLACE];
/// Where `PointerView`'s bytes (postcard) hold what the pointer functions read,
/// which [`Glue::pointer_view`] checks against the engine's description: three
/// button bytes, the wheel (two `f32`s), the modifiers and the cursor's place (two
/// `f32`s) come first and aren't read.
const POINTER_FREE_AT: u32 = 20;
const POINTER_OVER_VIEW_AT: u32 = 21;
const POINTER_ORIGIN_AT: u32 = 22;
const POINTER_DIRECTION_AT: u32 = 34;
/// Whether there is a block under the ray (an option's one byte), then the block.
const POINTER_HIT_AT: u32 = 46;
/// `patina.client.input.held(handle, id, key, len) -> held`: client code's
/// `input.held(@a)`, this machine's own action states [P1, D5; client-team, E2].
pub const INPUT_HELD: &str = "patina.client.input.held";
/// `patina.client.input.value(handle, id, key, len) -> (x, y, z)`.
pub const INPUT_VALUE: &str = "patina.client.input.value";
/// `patina.client.input.state(handle, key, len, which) -> bit`: whether the action
/// is held (`which` 0), was pressed this input tick (1) or let go (2), for this
/// machine's player's body only.
pub const INPUT_STATE: &str = "patina.client.input.state";
/// `patina.client.input.handle(handle, key, len) -> view handle`: the action's
/// handle in this machine's action states (its index in the action catalog), or -1
/// when `handle` is not this machine's player's body, or the machine has no such
/// action.
pub const INPUT_HANDLE: &str = "patina.client.input.handle";
/// Every input function client code's calls make.
pub const INPUT_FNS: [&str; 4] = [INPUT_HELD, INPUT_VALUE, INPUT_STATE, INPUT_HANDLE];

/// The camera function a camera member calls.
pub fn camera_fn_name(member: crate::bindings::ClientMember) -> Option<&'static str> {
    use crate::bindings::ClientMember as C;
    Some(match member {
        C::CameraPosition => CAMERA_POSITION,
        C::CameraForward => CAMERA_FORWARD,
        C::CameraUp => CAMERA_UP,
        C::CameraFov => CAMERA_FOV,
        C::CameraMode => CAMERA_MODE,
        _ => return None,
    })
}
/// The pointer function a pointer member calls.
pub fn pointer_fn_name(member: crate::bindings::ClientMember) -> Option<&'static str> {
    use crate::bindings::ClientMember as C;
    Some(match member {
        C::PointerFree => POINTER_FREE,
        C::PointerOverView => POINTER_OVER_VIEW,
        C::PointerOrigin => POINTER_ORIGIN,
        C::PointerDirection => POINTER_DIRECTION,
        C::PointerOnGround => POINTER_ON_GROUND,
        C::PointerBlock => POINTER_BLOCK,
        C::PointerFace => POINTER_FACE,
        _ => return None,
    })
}
/// The crosshair function a crosshair member calls.
pub fn crosshair_fn_name(member: crate::bindings::ClientMember) -> Option<&'static str> {
    use crate::bindings::ClientMember as C;
    Some(match member {
        C::CrosshairBlock => CROSSHAIR_BLOCK,
        C::CrosshairPlace => CROSSHAIR_PLACE,
        _ => return None,
    })
}
/// The most shapes one mod draws in a frame (the engine's `MAX_FRAME_SHAPES`).
pub const MOST_SHAPES: i32 = 2048;
/// Segments of a rope and of a ring.
const ROPE_SEGMENTS: i32 = 16;
const RING_SEGMENTS: i32 = 32;
/// The most line points one mod draws in a frame (the engine's
/// `MAX_FRAME_LINE_POINTS`): a shape that would pass it is left out, as one past
/// [`MOST_SHAPES`] is, never the whole frame [tier 1].
pub const MOST_POINTS: i32 = 65_536;
/// The line points each shape costs, as the engine counts them: a line its two ends,
/// a rope and a ring one more than their segments, a box 24 (two for each edge).
const LINE_POINTS: i32 = 2;
const ROPE_POINTS: i32 = ROPE_SEGMENTS + 1;
const RING_POINTS: i32 = RING_SEGMENTS + 1;
const BOX_POINTS: i32 = 24;

/// What the frame system and client code share, in globals.
#[derive(Clone, Copy, Debug)]
pub struct ClientState {
    /// The frame's shape buffer (two bytes kept in front for the count), or 0
    /// before the frame's first shape.
    pub buf: GlobalId,
    /// Bytes of shapes in it, and how many.
    pub len: GlobalId,
    pub count: GlobalId,
    /// Line points in it, as the engine counts them [tier 1].
    pub points: GlobalId,
    /// The entity's run faulted: its code returns at once, up to the system.
    pub faulted: GlobalId,
    /// This frame's `dt`, as an `f32`'s bits.
    pub dt: GlobalId,
    /// The side `start` was told: 1 on a client.
    pub side: GlobalId,
}

impl ClientState {
    pub fn new(m: &mut Module) -> Self {
        Self {
            buf: m.global(0),
            len: m.global(0),
            count: m.global(0),
            points: m.global(0),
            faulted: m.global(0),
            dt: m.global(0),
            side: m.global(0),
        }
    }
}

/// One client component's `on frame`.
pub struct FrameRun<'a> {
    pub component: usize,
    pub handler: &'a HandlerSig,
    /// The component, then what it needs.
    pub reach: Vec<usize>,
    /// What its body touches: the parts the run reads and writes back
    /// ([`crate::frames::Touch::client`]).
    pub access: Option<&'a patina_sema::access::Access>,
}

/// One client handler of a `sync` event [C9]: the client component, its handler
/// (`on hero.leveled_up`), what it reaches, and the event's full key
/// (`<mod>:<component>.<event>`), as the machine is told it.
pub struct SyncRun<'a> {
    pub component: usize,
    pub handler: &'a HandlerSig,
    pub reach: Vec<usize>,
    pub key: String,
    /// What its body touches, as [`FrameRun::access`].
    pub access: Option<&'a patina_sema::access::Access>,
}

/// One client handler of this machine's press or release of an action [P1, P6;
/// client-team, E2]: the client component, its handler (`on press(@game:zoom)`),
/// what it reaches, the action's key and whether it hears the release.
pub struct PressRun<'a> {
    pub component: usize,
    pub handler: &'a HandlerSig,
    pub reach: Vec<usize>,
    pub key: String,
    pub release: bool,
    /// What its body touches, as [`FrameRun::access`] (criterion 4's C07; batch M).
    pub access: Option<&'a patina_sema::access::Access>,
}

/// The client system that runs client code's presses and releases: a `ClientTick`
/// system, so each runs once per input tick, as the tick's action states say.
pub const SYSTEM_INPUT: &str = "patina_input";
/// Its function.
pub const INPUT_FN: &str = "patina.sys.input";

/// The client system that runs client code's handlers of `sync` events.
pub const SYSTEM_SYNCED: &str = "patina_synced";
/// Its function.
pub const SYNCED_FN: &str = "patina.sys.synced";

/// The values a style a call names passes ([`STYLE_VALUES`]).
fn style_params() -> [ValTy; STYLE_VALUES] {
    [
        ValTy::I32,
        ValTy::I64,
        ValTy::I64,
        ValTy::I64,
        ValTy::F64,
        ValTy::I32,
        ValTy::F64,
        ValTy::I32,
    ]
}

/// The encoder of a drawing call whose ends are all places: `{base}.aa`.
pub(crate) fn plain(base: &str) -> String {
    match base {
        RING => format!("{base}.a"),
        _ => format!("{base}.aa"),
    }
}

fn g(id: GlobalId) -> Expr {
    Expr::Op(Operand::Global(id))
}

/// The encoding of the shapes: each kind's variant, `FramePoint::At`'s, and the
/// style every shape is drawn with (this rung's fixed rope colour, 2 px, tested
/// against depth), from the engine's schema; a changed shape is a build error.
pub struct Shapes {
    pub rope: u8,
    pub line: u8,
    pub ring: u8,
    pub at: u8,
    pub socket: u8,
    /// `FrameShape::Box`'s, or why this compiler can't draw the engine's box: asked
    /// only by a mod that draws one [tier 1].
    pub boxed: Result<u8, String>,
    pub style: Vec<u8>,
    /// `Color::Srgba8` and `DepthMode::Always`: a style a call names [items-screens-1].
    pub srgba: u8,
    pub always: u8,
    pub occluded: u8,
}

impl Glue<'_> {
    /// Host member `kind.name`'s function, as the host describes it: its interface
    /// (with the contract's version) and its name (client for rung 14, E3).
    pub(crate) fn host_fn(&self, kind: &str, name: &str) -> Result<(String, String), String> {
        let f = &self.bundle.description.member(kind, name)?.function;
        let (iface, func) = f
            .split_once('#')
            .ok_or_else(|| format!("`{kind}.{name}` names `{f}`, not a function"))?;
        Ok((self.iface(iface), func.to_string()))
    }

    /// The frame clock as the host describes it: its type id, after checking its
    /// first field is the `f32` `dt_secs` this compiler reads.
    pub(crate) fn frame_clock(&self) -> Result<u64, String> {
        let r = self
            .bundle
            .description
            .resources
            .get("frame_clock")
            .ok_or("this engine publishes no frame clock (`resources.frame_clock`, E3)")?;
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the frame clock's payload `{}` has no schema", r.payload))?
            .shape;
        let first = match shape {
            patina_host::schema::Ty::Ref(t) => self
                .bundle
                .schemas
                .fields(t)?
                .first()
                .map(|f| (f.name.clone(), f.ty.clone())),
            _ => None,
        };
        match first {
            Some((name, patina_host::schema::Ty::Prim(patina_host::schema::Prim::F32)))
                if name == "dt_secs" =>
            {
                Ok(r.type_id)
            }
            other => Err(format!(
                "the frame clock starts with {other:?}, not `dt_secs: f32`, which this compiler reads"
            )),
        }
    }

    /// `manifold:local_player`'s type id, as the host describes it (E4).
    pub(crate) fn local_player(&self) -> Result<u64, String> {
        self.bundle
            .description
            .resources
            .get("local_player")
            .map(|r| r.type_id)
            .ok_or_else(|| {
                "this engine tells client code no local player (`resources.local_player`, E4): `me` isn't built against it"
                    .to_string()
            })
    }

    /// `manifold:camera_view`'s type id, after checking `CameraView` starts with what
    /// this compiler reads at fixed offsets: `position` (`[f64; 3]`), `forward` and
    /// `up` (`[f32; 3]`), `fov_y_rad` (`f32`) [P6; reach-1].
    pub(crate) fn camera_view(&self) -> Result<u64, String> {
        use patina_host::schema::{Prim, Ty as S};
        let r = self
            .bundle
            .description
            .resources
            .get("camera_view")
            .ok_or("this engine tells client code no camera (`resources.camera_view`)")?;
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the camera's payload `{}` has no schema", r.payload))?
            .shape;
        let S::Ref(t) = shape else {
            return Err(format!("the camera's payload is {shape:?}, not a record"));
        };
        let fields = self.bundle.schemas.fields(t)?;
        let arr = |p: Prim| S::Array(Box::new(S::Prim(p)), 3);
        let want = [
            ("position", arr(Prim::F64)),
            ("forward", arr(Prim::F32)),
            ("up", arr(Prim::F32)),
            ("fov_y_rad", S::Prim(Prim::F32)),
        ];
        let same = fields.len() >= want.len()
            && fields
                .iter()
                .zip(&want)
                .all(|(f, (n, ty))| f.name == *n && f.ty == *ty);
        if !same {
            let have: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {:?}", f.name, f.ty))
                .collect();
            return Err(format!(
                "the camera starts with {have:?}, not the eye, its directions and its field of view this compiler reads"
            ));
        }
        Ok(r.type_id)
    }

    /// A camera function ([`CAMERA_FNS`]): the frame's camera read once, and the
    /// member's values from its fixed offsets (the eye's `f64`s; a direction's and
    /// the field of view's `f32`s, as `f64`s). No camera yet: the run is marked
    /// faulted and gives zeros, and the calling client code returns, as for [`ME`].
    pub(crate) fn camera_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        if name == CAMERA_MODE {
            return self.camera_mode_fn(m);
        }
        let st = self.client_state(m);
        let id = self.camera_view()?;
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        // (offset, f64 or f32, how many)
        let (at, wide, n) = match name {
            CAMERA_POSITION => (0, true, 3),
            CAMERA_FORWARD => (24, false, 3),
            CAMERA_UP => (36, false, 3),
            CAMERA_FOV => (48, false, 1),
            other => return Err(format!("`{other}` is no camera function")),
        };
        let mut b = FnBuilder::new(name, vec![], vec![ValTy::F64; n]);
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), r.clone()];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![Operand::F64(0f64.to_bits()); n]);
        });
        let cur = b.load(MemTy::I32, r.clone(), po);
        let mut out = Vec::new();
        for k in 0..n as u32 {
            let v = if wide {
                b.load(MemTy::F64, l(cur), at + 8 * k)
            } else {
                let bits = b.load(MemTy::I32, l(cur), at + 4 * k);
                b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits))
            };
            out.push(l(v));
        }
        b.ret(out);
        Ok(b.finish())
    }

    /// `manifold:pointer_view`'s type id, after checking `PointerView` is, field by
    /// field, what this compiler reads at fixed offsets up to `hit`, and that a
    /// `PointerHit` starts with its block (`[i32; 3]`) and its face (`[i8; 3]`)
    /// [P6; tier 1]. An engine from before the pointer was published has none.
    pub(crate) fn pointer_view(&self) -> Result<u64, String> {
        use patina_host::schema::{Prim, Ty as S};
        let r = self.bundle.description.resources.get("pointer_view").ok_or(
            "this engine tells client code no pointer (`resources.pointer_view`): `pointer` isn't built against it",
        )?;
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the pointer's payload `{}` has no schema", r.payload))?
            .shape;
        let S::Ref(t) = shape else {
            return Err(format!("the pointer's payload is {shape:?}, not a record"));
        };
        let arr = |p: Prim, n: usize| S::Array(Box::new(S::Prim(p)), n);
        let starts_with = |ty: &str, want: &[(&str, S)]| -> Result<bool, String> {
            let fields = self.bundle.schemas.fields(ty)?;
            Ok(fields.len() >= want.len()
                && fields
                    .iter()
                    .zip(want)
                    .all(|(f, (n, ty))| f.name == *n && f.ty == *ty))
        };
        let have = |ty: &str| -> Result<Vec<String>, String> {
            Ok(self
                .bundle
                .schemas
                .fields(ty)?
                .iter()
                .map(|f| format!("{}: {:?}", f.name, f.ty))
                .collect())
        };
        // Its offsets ([`POINTER_FREE_AT`] and the rest) are these fields' widths.
        let view = [
            ("buttons_held", S::Prim(Prim::U8)),
            ("buttons_pressed", S::Prim(Prim::U8)),
            ("buttons_released", S::Prim(Prim::U8)),
            ("wheel", arr(Prim::F32, 2)),
            ("modifiers", S::Prim(Prim::U8)),
            ("cursor_px", arr(Prim::F32, 2)),
            ("cursor_free", S::Prim(Prim::Bool)),
            ("over_viewport", S::Prim(Prim::Bool)),
            ("ray_origin", arr(Prim::F32, 3)),
            ("ray_dir", arr(Prim::F32, 3)),
            ("hit", S::Option(Box::new(S::Ref("PointerHit".into())))),
        ];
        if !starts_with(t, &view)? {
            return Err(format!(
                "the pointer is {:?}, not the buttons, the cursor, its ray and the block under it this compiler reads",
                have(t)?
            ));
        }
        let hit = [("pos", arr(Prim::I32, 3)), ("normal", arr(Prim::I8, 3))];
        if !starts_with("PointerHit", &hit)? {
            return Err(format!(
                "the block under the pointer starts with {:?}, not its place and its face, which this compiler reads",
                have("PointerHit")?
            ));
        }
        Ok(r.type_id)
    }

    /// A pointer function ([`POINTER_FNS`]): the tick's pointer read once, and the
    /// member's values from its bytes. `free` and `over_view` are a byte each; the
    /// ray's start and direction three `f32`s each, given as `f64`s; the block under
    /// it follows an option's byte, its place three zigzag varints and its face
    /// three signed bytes. `on_ground(height)` is worked out here from the ray: no
    /// engine call. No pointer yet: the run is marked faulted and gives zeros, and
    /// the calling client code returns (`client_faults`), as for [`ME`].
    pub(crate) fn pointer_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        let st = self.client_state(m);
        let id = self.pointer_view()?;
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        // An optional place or direction: whether it is there, then its three.
        let maybe = |of: ValTy| vec![ValTy::I32, of, of, of];
        let (params, results) = match name {
            POINTER_FREE | POINTER_OVER_VIEW => (vec![], vec![ValTy::I32]),
            POINTER_ORIGIN | POINTER_DIRECTION => (vec![], vec![ValTy::F64; 3]),
            POINTER_ON_GROUND => (vec![ValTy::F64], maybe(ValTy::F64)),
            POINTER_BLOCK => (vec![], maybe(ValTy::I64)),
            POINTER_FACE => (vec![], maybe(ValTy::F64)),
            other => return Err(format!("`{other}` is no pointer function")),
        };
        let mut b = FnBuilder::new(name, params, results.clone());
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), r.clone()];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(zeros(&results));
        });
        let cur = b.load(MemTy::I32, r.clone(), po);
        // Three `f32`s from `at`, as `f64`s.
        let three = |b: &mut FnBuilder, at: u32| -> Vec<Operand> {
            (0..3)
                .map(|k| {
                    let bits = b.load(MemTy::I32, l(cur), at + 4 * k);
                    l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits)))
                })
                .collect()
        };
        // `none` unless there is a block under the ray; then where its bytes start.
        let hit = |b: &mut FnBuilder| -> patina_ir::Local {
            let there = b.load(MemTy::U8, l(cur), POINTER_HIT_AT);
            let nothing = b.un(UnOp::Eqz, ValTy::I32, l(there));
            b.if_(l(nothing), |b| b.ret(zeros(&results)));
            b.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    l(cur),
                    i32c(POINTER_HIT_AT as i32 + 1),
                ),
            )
        };
        match name {
            POINTER_FREE | POINTER_OVER_VIEW => {
                let at = if name == POINTER_FREE {
                    POINTER_FREE_AT
                } else {
                    POINTER_OVER_VIEW_AT
                };
                let bit = b.load(MemTy::U8, l(cur), at);
                b.ret(vec![l(bit)]);
            }
            POINTER_ORIGIN => {
                let v = three(&mut b, POINTER_ORIGIN_AT);
                b.ret(v);
            }
            POINTER_DIRECTION => {
                let v = three(&mut b, POINTER_DIRECTION_AT);
                b.ret(v);
            }
            // Where the ray meets the level plane at the height: `none` when it
            // is level (a ray of no direction is), and when the plane is behind
            // it. The height is given back as it was asked, not as the sum's.
            POINTER_ON_GROUND => {
                let height = b.param(0);
                let o = three(&mut b, POINTER_ORIGIN_AT);
                let d = three(&mut b, POINTER_DIRECTION_AT);
                let zero = || Operand::F64(0f64.to_bits());
                let f = |b: &mut FnBuilder, op: BinOp, x: Operand, y: Operand| {
                    l(b.set(ValTy::F64, Expr::Bin(op, ValTy::F64, x, y)))
                };
                let level = b.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::F64, d[1].clone(), zero()),
                );
                b.if_(l(level), |b| b.ret(zeros(&results)));
                let rise = f(&mut b, BinOp::Sub, l(height), o[1].clone());
                let along = f(&mut b, BinOp::DivS, rise, d[1].clone());
                // Not `along < 0`: a sum that is no number is no place either.
                let ahead = b.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::F64, along.clone(), zero()),
                );
                let behind = b.un(UnOp::Eqz, ValTy::I32, l(ahead));
                b.if_(l(behind), |b| b.ret(zeros(&results)));
                let dx = f(&mut b, BinOp::Mul, along.clone(), d[0].clone());
                let x = f(&mut b, BinOp::Add, o[0].clone(), dx);
                let dz = f(&mut b, BinOp::Mul, along, d[2].clone());
                let z = f(&mut b, BinOp::Add, o[2].clone(), dz);
                b.ret(vec![i32c(1), x, l(height), z]);
            }
            // Each of the place's three: a varint, then its sign from its low bit.
            POINTER_BLOCK => {
                let at = hit(&mut b);
                let mut out = vec![i32c(1)];
                for _ in 0..3 {
                    let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    let shift = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    b.loop_(|b| {
                        let byte = b.load(MemTy::U8, l(at), 0);
                        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
                        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
                        let low = b.un(UnOp::ExtendU, ValTy::I32, l(low));
                        let part = b.set(
                            ValTy::I64,
                            Expr::Bin(BinOp::Shl, ValTy::I64, l(low), l(shift)),
                        );
                        b.assign(v, Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)));
                        b.assign(shift, Expr::Bin(BinOp::Add, ValTy::I64, l(shift), i64c(7)));
                        let more = b.bin32(BinOp::And, l(byte), i32c(0x80));
                        b.emit(Inst::BrIf(l(more), 0));
                    });
                    let half = b.bin64(BinOp::ShrU, l(v), i64c(1));
                    let odd = b.bin64(BinOp::And, l(v), i64c(1));
                    let sign = b.bin64(BinOp::Sub, i64c(0), l(odd));
                    out.push(l(b.bin64(BinOp::Xor, l(half), l(sign))));
                }
                b.ret(out);
            }
            // Past the place's three varints, the face: three signed bytes.
            POINTER_FACE => {
                let at = hit(&mut b);
                for _ in 0..3 {
                    b.loop_(|b| {
                        let byte = b.load(MemTy::U8, l(at), 0);
                        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
                        let more = b.bin32(BinOp::And, l(byte), i32c(0x80));
                        b.emit(Inst::BrIf(l(more), 0));
                    });
                }
                let mut out = vec![i32c(1)];
                for k in 0..3 {
                    let byte = b.load(MemTy::U8, l(at), k);
                    let up = b.bin32(BinOp::Shl, l(byte), i32c(24));
                    let signed = b.bin32(BinOp::ShrS, l(up), i32c(24));
                    let wide = b.un(UnOp::ExtendS, ValTy::I32, l(signed));
                    out.push(l(b.un(UnOp::I64ToF64, ValTy::I64, l(wide))));
                }
                b.ret(out);
            }
            _ => unreachable!("checked above"),
        }
        Ok(b.finish())
    }

    /// `manifold:cursor_target_view`'s type id, after checking `CursorTargetView` is
    /// an optional hit and a hit starts with the block hit and the cell in front of
    /// its face (`[i32; 3]` each), which is all this compiler reads [reach]. An
    /// engine from before the cursor target was published has none.
    pub(crate) fn cursor_target_view(&self) -> Result<u64, String> {
        use patina_host::schema::{Prim, Ty as S};
        let r = self.bundle.description.resources.get("cursor_target").ok_or(
            "this engine tells client code no crosshair (`resources.cursor_target`): `crosshair` isn't built against it",
        )?;
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the crosshair's payload `{}` has no schema", r.payload))?
            .shape;
        let S::Ref(t) = shape else {
            return Err(format!(
                "the crosshair's payload is {shape:?}, not a record"
            ));
        };
        let arr = S::Array(Box::new(S::Prim(Prim::I32)), 3);
        let fields = self.bundle.schemas.fields(t)?;
        let S::Option(hit) = fields
            .first()
            .filter(|f| f.name == "hit" && fields.len() == 1)
            .map(|f| &f.ty)
            .ok_or_else(|| format!("the crosshair `{t}` is not one optional hit"))?
        else {
            return Err(format!("the crosshair `{t}`'s hit is not optional"));
        };
        let S::Ref(hit) = hit.as_ref() else {
            return Err(format!("the crosshair's hit is {hit:?}, not a record"));
        };
        let have = self.bundle.schemas.fields(hit)?;
        let want = [("block_pos", arr.clone()), ("adjacent_pos", arr)];
        if have.len() < want.len()
            || !have
                .iter()
                .zip(&want)
                .all(|(f, (n, ty))| f.name == *n && f.ty == *ty)
        {
            return Err(format!(
                "the crosshair's hit starts with {:?}, not the block hit and the cell in front of its face, which this compiler reads",
                have.iter()
                    .map(|f| format!("{}: {:?}", f.name, f.ty))
                    .collect::<Vec<_>>()
            ));
        }
        Ok(r.type_id)
    }

    /// A crosshair function ([`CROSSHAIR_FNS`]): the frame's cursor target read, and
    /// the block hit (`block`) or the cell in front of the face hit (`place`), each
    /// three zigzag varints after the option's byte. Nothing in reach, or no target
    /// yet: `none` [reach].
    pub(crate) fn crosshair_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        let id = self.cursor_target_view()?;
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        let skip = match name {
            CROSSHAIR_BLOCK => 0,
            CROSSHAIR_PLACE => 3,
            other => return Err(format!("`{other}` is no crosshair function")),
        };
        let results = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64];
        let mut b = FnBuilder::new(name, vec![], results.clone());
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), r.clone()];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(zeros(&results)));
        let cur = b.load(MemTy::I32, r.clone(), po);
        let len = b.load(MemTy::I32, r, po + 4);
        // The hit's option byte: nothing under the crosshair.
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(zeros(&results)));
        let there = b.load(MemTy::U8, l(cur), 0);
        let nothing = b.un(UnOp::Eqz, ValTy::I32, l(there));
        b.if_(l(nothing), |b| b.ret(zeros(&results)));
        let at = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, l(cur), i32c(1)),
        );
        // Six varints: the block's three, then the cell's.
        let mut out = vec![i32c(1)];
        for k in 0..6 {
            let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
            let shift = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.loop_(|b| {
                let byte = b.load(MemTy::U8, l(at), 0);
                b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
                let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
                let low = b.un(UnOp::ExtendU, ValTy::I32, l(low));
                let part = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Shl, ValTy::I64, l(low), l(shift)),
                );
                b.assign(v, Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)));
                b.assign(shift, Expr::Bin(BinOp::Add, ValTy::I64, l(shift), i64c(7)));
                let more = b.bin32(BinOp::And, l(byte), i32c(0x80));
                b.emit(Inst::BrIf(l(more), 0));
            });
            if (skip..skip + 3).contains(&k) {
                let half = b.bin64(BinOp::ShrU, l(v), i64c(1));
                let odd = b.bin64(BinOp::And, l(v), i64c(1));
                let sign = b.bin64(BinOp::Sub, i64c(0), l(odd));
                out.push(l(b.bin64(BinOp::Xor, l(half), l(sign))));
            }
        }
        b.ret(out);
        Ok(b.finish())
    }

    /// [`ME`]: the player at this machine as a `Player` (connection, lasting id's
    /// high and low halves, body; the body's id is this machine's handle, as every
    /// entity's is in client code). Its
    /// bytes are `LocalPlayerView`'s: the body (LEB128), the lasting id (16 bytes,
    /// big-endian halves, as the engine splits a `player-id`), the connection
    /// (LEB128). None yet: the run is marked faulted and gives zeros, and the
    /// calling client code returns (`client_faults`).
    pub(crate) fn me_fn(&self, m: &mut Module) -> Result<Function, String> {
        let st = self.client_state(m);
        let id = self.local_player()?;
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        let mut b = FnBuilder::new(ME, vec![], vec![ValTy::I64; 5]);
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), r.clone()];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![i64c(0); 5]);
        });
        let cur = b.load(MemTy::I32, r.clone(), po);
        let leb = |b: &mut FnBuilder| -> patina_ir::Local {
            let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
            let shift = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.loop_(|b| {
                let byte = b.load(MemTy::U8, l(cur), 0);
                b.assign(cur, Expr::Bin(BinOp::Add, ValTy::I32, l(cur), i32c(1)));
                let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
                let low = b.un(UnOp::ExtendU, ValTy::I32, l(low));
                let part = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Shl, ValTy::I64, l(low), l(shift)),
                );
                b.assign(v, Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)));
                b.assign(shift, Expr::Bin(BinOp::Add, ValTy::I64, l(shift), i64c(7)));
                let more = b.bin32(BinOp::And, l(byte), i32c(0x80));
                b.emit(Inst::BrIf(l(more), 0));
            });
            v
        };
        let half = |b: &mut FnBuilder| -> patina_ir::Local {
            let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
            for k in 0..8u32 {
                let byte = b.load(MemTy::U8, l(cur), k);
                let byte = b.un(UnOp::ExtendU, ValTy::I32, l(byte));
                let shifted = b.set(ValTy::I64, Expr::Bin(BinOp::Shl, ValTy::I64, l(v), i64c(8)));
                b.assign(v, Expr::Bin(BinOp::Or, ValTy::I64, l(shifted), l(byte)));
            }
            b.assign(cur, Expr::Bin(BinOp::Add, ValTy::I32, l(cur), i32c(8)));
            v
        };
        let body = leb(&mut b);
        let high = half(&mut b);
        let low = half(&mut b);
        let peer = leb(&mut b);
        b.ret(vec![l(peer), l(high), l(low), l(body), l(body)]);
        Ok(b.finish())
    }

    /// A client resource's type id, as the host describes it.
    pub(crate) fn client_resource(&self, name: &str) -> Result<u64, String> {
        self.bundle
            .description
            .resources
            .get(name)
            .map(|r| r.type_id)
            .ok_or_else(|| {
                format!(
                    "this engine publishes no `resources.{name}` for client code (items-screens-1's E2): client code's input isn't built against it"
                )
            })
    }

    /// The bytes of client resource `id` this run: whether there are any, where
    /// they are and how many.
    fn resource_bytes(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        id: u64,
    ) -> Result<(patina_ir::Local, patina_ir::Local, patina_ir::Local), String> {
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), r.clone()];
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let ptr = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let len = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(has), |b| {
            let p = b.load(MemTy::I32, r.clone(), po);
            let n = b.load(MemTy::I32, r.clone(), po + 4);
            b.assign(ptr, Expr::Op(l(p)));
            b.assign(len, Expr::Op(l(n)));
        });
        Ok((has, ptr, len))
    }

    /// [`INPUT_HANDLE`]: `manifold:local_player`'s body (its first LEB128) must be
    /// `handle`; then the action's index in `manifold:action_catalog_view` (a list
    /// of keys, each its length and bytes), found by key. A view handle is resolved
    /// at every call: the catalog renumbers when a reload adds an action.
    pub(crate) fn input_handle_fn(&self, m: &mut Module) -> Result<Function, String> {
        let me = self.local_player()?;
        let catalog = self.client_resource("action_catalog")?;
        let mut b = FnBuilder::new(
            INPUT_HANDLE,
            vec![ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (handle, key, len) = (b.param(0), b.param(1), b.param(2));
        let (has, p, _) = self.resource_bytes(&mut b, m, me)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![i32c(-1)]));
        let body = patina_link::codec::read_varint(&mut b, p);
        let other = b.bin64(BinOp::Ne, l(body), l(handle));
        b.if_(l(other), |b| b.ret(vec![i32c(-1)]));
        let (has, p, _) = self.resource_bytes(&mut b, m, catalog)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![i32c(-1)]));
        let count = patina_link::codec::read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.if_(l(done), |b| b.ret(vec![i32c(-1)]));
            let n = patina_link::codec::read_varint32(b, p);
            let same = b.call_fn(
                patina_ir::runtime::STR_EQ,
                vec![l(p), l(n), l(key), l(len)],
                &[ValTy::I32],
            )[0];
            b.if_(l(same), |b| b.ret(vec![l(i)]));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(-1)]);
        Ok(b.finish())
    }

    /// [`INPUT_STATE`]: bit `h` of the `which`th bit set of
    /// `manifold:action_states_view` (`tick`, then `held`, `pressed`, `released`,
    /// each its length and bytes, a bit per view handle, low bit first).
    pub(crate) fn input_state_fn(&self, m: &mut Module) -> Result<Function, String> {
        let states = self.client_resource("action_states")?;
        let mut b = FnBuilder::new(
            INPUT_STATE,
            vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (handle, key, len, which) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let h = b.call_fn(INPUT_HANDLE, vec![l(handle), l(key), l(len)], &[ValTy::I32])[0];
        let missing = b.bin32(BinOp::LtS, l(h), i32c(0));
        b.if_(l(missing), |b| b.ret(vec![i32c(0)]));
        let (has, p, _) = self.resource_bytes(&mut b, m, states)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![i32c(0)]));
        let _tick = patina_link::codec::read_varint(&mut b, p);
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(k), l(which));
            b.emit(Inst::BrIf(l(done), 1));
            let n = patina_link::codec::read_varint32(b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let n = patina_link::codec::read_varint32(&mut b, p);
        let byte = b.bin32(BinOp::ShrU, l(h), i32c(3));
        let past = b.bin32(BinOp::GeU, l(byte), l(n));
        b.if_(l(past), |b| b.ret(vec![i32c(0)]));
        let at = b.bin32(BinOp::Add, l(p), l(byte));
        let bits = b.load(MemTy::U8, l(at), 0);
        let shift = b.bin32(BinOp::And, l(h), i32c(7));
        let moved = b.bin32(BinOp::ShrU, l(bits), l(shift));
        let bit = b.bin32(BinOp::And, l(moved), i32c(1));
        b.ret(vec![l(bit)]);
        Ok(b.finish())
    }

    /// [`INPUT_HELD`]: [`INPUT_STATE`]'s held bit.
    pub(crate) fn input_held_fn(&self) -> Function {
        let mut b = FnBuilder::new(
            INPUT_HELD,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let args = vec![l(b.param(0)), l(b.param(2)), l(b.param(3)), i32c(0)];
        let held = b.call_fn(INPUT_STATE, args, &[ValTy::I32])[0];
        b.ret(vec![l(held)]);
        b.finish()
    }

    /// [`INPUT_VALUE`]: the action's entry in the view's `values` (after the three
    /// bit sets and `press_counts`, each entry a view handle and three `f32`s);
    /// zeros when it has none, for another body, or an action this machine lacks.
    pub(crate) fn input_value_fn(&self, m: &mut Module) -> Result<Function, String> {
        let states = self.client_resource("action_states")?;
        let mut b = FnBuilder::new(
            INPUT_VALUE,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::F64; 3],
        );
        let zero = || vec![Operand::F64(0f64.to_bits()); 3];
        let (handle, key, len) = (b.param(0), b.param(2), b.param(3));
        let h = b.call_fn(INPUT_HANDLE, vec![l(handle), l(key), l(len)], &[ValTy::I32])[0];
        let missing = b.bin32(BinOp::LtS, l(h), i32c(0));
        b.if_(l(missing), |b| b.ret(zero()));
        let (has, p, _) = self.resource_bytes(&mut b, m, states)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(zero()));
        let _tick = patina_link::codec::read_varint(&mut b, p);
        for _ in 0..3 {
            let n = patina_link::codec::read_varint32(&mut b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
        }
        // `press_counts`: a view handle and a byte each.
        let counts = patina_link::codec::read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(counts));
            b.emit(Inst::BrIf(l(done), 1));
            let _ = patina_link::codec::read_varint(b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let values = patina_link::codec::read_varint32(&mut b, p);
        b.assign(i, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(values));
            b.emit(Inst::BrIf(l(done), 1));
            let which = patina_link::codec::read_varint32(b, p);
            let this = b.bin32(BinOp::Eq, l(which), l(h));
            b.if_(l(this), |b| {
                let v: Vec<Operand> = (0..3u32)
                    .map(|k| {
                        let bits = b.load(MemTy::I32, l(p), 4 * k);
                        l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits)))
                    })
                    .collect();
                b.ret(v);
            });
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(12)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(zero());
        Ok(b.finish())
    }

    /// The client state, made on first use.
    pub(crate) fn client_state(&self, m: &mut Module) -> ClientState {
        *self
            .client
            .borrow_mut()
            .get_or_insert_with(|| ClientState::new(m))
    }

    pub(crate) fn shapes(&self) -> Result<Shapes, String> {
        let s = &self.bundle.schemas;
        let fields = |ty: &str, name: &str, want: &[&str]| -> Result<u8, String> {
            let v = s.variant(ty, name)?;
            let have: Vec<&str> = match &v.payload {
                Payload::Struct(f) => f.iter().map(|f| f.name.as_str()).collect(),
                Payload::Tuple(t) => (0..t.len()).map(|_| "").collect(),
                Payload::Unit => vec![],
            };
            if !want.is_empty() && have != want {
                return Err(format!(
                    "the engine's `{ty}::{name}` is {have:?}, which this compiler does not draw"
                ));
            }
            u8::try_from(v.index)
                .ok()
                .filter(|i| *i < 128)
                .ok_or_else(|| format!("`{ty}::{name}`'s index is past one byte"))
        };
        let rope = fields(
            "FrameShape",
            "Rope",
            &["from", "to", "sag", "segments", "style"],
        )?;
        let line = fields("FrameShape", "Line", &["from", "to", "style"])?;
        let ring = fields(
            "FrameShape",
            "Ring",
            &["centre", "normal", "radius", "segments", "style"],
        )?;
        let boxed = fields("FrameShape", "Box", &["min", "max", "rotation", "style"]);
        let at = fields("FramePoint", "At", &[])?;
        let socket = fields("FramePoint", "Socket", &["entity", "socket", "offset"])?;
        let names: Vec<&str> = s.fields("Style")?.iter().map(|f| f.name.as_str()).collect();
        if names != ["edge", "fill", "width_px", "depth"] {
            return Err(format!(
                "the engine's `Style` is {names:?}, which this compiler does not draw"
            ));
        }
        let srgba = fields("Color", "Srgba8", &[])?;
        let occluded = fields("DepthMode", "Occluded", &[])?;
        // edge: Srgba8([0xc8, 0x9b, 0x5a, 255]); fill: none; width 2 px; depth tested.
        let mut style = vec![srgba, 0xc8, 0x9b, 0x5a, 0xff, 0];
        style.extend(2.0f32.to_le_bytes());
        style.push(occluded);
        let always = fields("DepthMode", "Always", &[])?;
        Ok(Shapes {
            rope,
            line,
            ring,
            at,
            socket,
            boxed,
            style,
            srgba,
            always,
            occluded,
        })
    }

    /// Where the next `shapes` shapes of `points` line points go, or 0 when they
    /// would pass the frame's most shapes or most points: the buffer is taken on the
    /// frame's first shape, with room for the most. When there is room the shapes
    /// and their points are counted at once: the caller writes them and adds their
    /// bytes ([`Self::shape_in`]).
    fn shape_at(
        &self,
        b: &mut FnBuilder,
        st: ClientState,
        most_bytes: i32,
        shapes: i32,
        points: i32,
    ) -> patina_ir::Local {
        let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let count = b.set(ValTy::I32, g(st.count));
        let count = b.bin32(BinOp::Add, l(count), i32c(shapes));
        let room = b.bin32(BinOp::LeS, l(count), i32c(MOST_SHAPES));
        let drawn = b.set(ValTy::I32, g(st.points));
        let drawn = b.bin32(BinOp::Add, l(drawn), i32c(points));
        let fits = b.bin32(BinOp::LeS, l(drawn), i32c(MOST_POINTS));
        let room = b.bin32(BinOp::And, l(room), l(fits));
        b.if_(l(room), |b| {
            // Counted in here, so each encoder adds only its bytes after.
            b.emit(Inst::SetGlobal(st.count, l(count)));
            b.emit(Inst::SetGlobal(st.points, l(drawn)));
            let buf = b.set(ValTy::I32, g(st.buf));
            let none = b.un(UnOp::Eqz, ValTy::I32, l(buf));
            b.if_(l(none), |b| {
                let p = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![i32c(MOST_SHAPES * most_bytes + 2), i32c(8)],
                    &[ValTy::I32],
                )[0];
                b.emit(Inst::SetGlobal(st.buf, l(p)));
                b.emit(Inst::SetGlobal(st.len, i32c(0)));
            });
            let buf = b.set(ValTy::I32, g(st.buf));
            let len = b.set(ValTy::I32, g(st.len));
            let p = b.bin32(BinOp::Add, l(buf), l(len));
            b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(2)));
        });
        at
    }

    /// The `size` bytes of the shapes at the buffer's end are in (they were counted
    /// by [`Self::shape_at`]).
    fn shape_in(b: &mut FnBuilder, st: ClientState, size: i32) {
        let len = b.set(ValTy::I32, g(st.len));
        let len = b.bin32(BinOp::Add, l(len), i32c(size));
        b.emit(Inst::SetGlobal(st.len, l(len)));
    }

    /// A ring the engine would refuse, and with it the whole frame, mended or left
    /// out: a negative radius is taken as its length, as a box's size is; a ring
    /// whose normal has no length (its square under 1e-12, as the engine reads it)
    /// is left out. The radius, and whether the ring is drawn [tier 1].
    fn ring_guard(
        b: &mut FnBuilder,
        normal: &[patina_ir::Local],
        radius: patina_ir::Local,
    ) -> (patina_ir::Local, patina_ir::Local) {
        let r = b.set(ValTy::F64, Expr::Un(UnOp::FAbs, ValTy::F64, l(radius)));
        let sq = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::Mul, ValTy::F64, l(normal[0]), l(normal[0])),
        );
        for n in &normal[1..] {
            let nn = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(*n), l(*n)));
            b.assign(sq, Expr::Bin(BinOp::Add, ValTy::F64, l(sq), l(nn)));
        }
        let some = b.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GeS,
                ValTy::F64,
                l(sq),
                Operand::F64(1.0e-12f64.to_bits()),
            ),
        );
        (r, some)
    }

    /// Whether every one of `vals` is finite, with one compare for them all: `v - v`
    /// is 0 for a finite value and NaN for any other, and `(0 + v) - v` is the same,
    /// while NaN stays NaN; so the chain `((v0 - v0) + v1) - v1 …` equals itself only
    /// when every one is finite. Each step reads the one before off the stack.
    fn finite(b: &mut FnBuilder, vals: &[patina_ir::Local]) -> patina_ir::Local {
        let Some((first, rest)) = vals.split_first() else {
            return b.set(ValTy::I32, Expr::Op(i32c(1)));
        };
        let mut acc = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::Sub, ValTy::F64, l(*first), l(*first)),
        );
        for v in rest {
            let up = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(acc), l(*v)));
            acc = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(up), l(*v)));
        }
        b.set(ValTy::I32, Expr::Bin(BinOp::Eq, ValTy::F64, l(acc), l(acc)))
    }

    fn point(b: &mut FnBuilder, at: patina_ir::Local, off: u32, tag: u8, xyz: &[patina_ir::Local]) {
        b.store(MemTy::U8, l(at), off, i32c(i32::from(tag)));
        for (k, v) in xyz.iter().enumerate() {
            b.store(MemTy::F64, l(at), off + 1 + 8 * k as u32, l(*v));
        }
    }

    fn f32_at(b: &mut FnBuilder, at: patina_ir::Local, off: u32, v: Operand) {
        let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, v);
        b.store(MemTy::I32, l(at), off, l(bits));
    }

    /// [`ROPE`]: kind, `At(from)`, `At(to)`, sag (`f32`), 16 segments, the style.
    pub(crate) fn rope_fn(&self, m: &mut Module, sh: &Shapes, most: i32) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(plain(ROPE), vec![ValTy::F64; 7], vec![]);
        let v: Vec<_> = (0..7).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 25 + 4 + 1 + sh.style.len() as i32;
        let ok = Self::finite(&mut b, &v);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, ROPE_POINTS);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.rope)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                Self::point(b, at, 26, sh.at, &v[3..6]);
                Self::f32_at(b, at, 51, l(v[6]));
                b.store(MemTy::U8, l(at), 55, i32c(ROPE_SEGMENTS));
                Self::const_bytes(b, at, 56, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`LINE`]: kind, `At(from)`, `At(to)`, the style.
    pub(crate) fn line_fn(&self, m: &mut Module, sh: &Shapes, most: i32) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(plain(LINE), vec![ValTy::F64; 6], vec![]);
        let v: Vec<_> = (0..6).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 25 + sh.style.len() as i32;
        let ok = Self::finite(&mut b, &v);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, LINE_POINTS);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.line)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                Self::point(b, at, 26, sh.at, &v[3..6]);
                Self::const_bytes(b, at, 51, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`RING`]: kind, `At(centre)`, the normal (`[f32; 3]`), the radius (`f32`),
    /// 32 segments, the style.
    pub(crate) fn ring_fn(&self, m: &mut Module, sh: &Shapes, most: i32) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(plain(RING), vec![ValTy::F64; 7], vec![]);
        let mut v: Vec<_> = (0..7).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 12 + 4 + 1 + sh.style.len() as i32;
        let (r, drawn) = Self::ring_guard(&mut b, &v[3..6], v[6]);
        v[6] = r;
        let ok = Self::finite(&mut b, &v);
        let ok = b.bin32(BinOp::And, l(ok), l(drawn));
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, RING_POINTS);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.ring)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                for k in 0..3 {
                    Self::f32_at(b, at, 26 + 4 * k as u32, l(v[3 + k]));
                }
                Self::f32_at(b, at, 38, l(v[6]));
                b.store(MemTy::U8, l(at), 42, i32c(RING_SEGMENTS));
                Self::const_bytes(b, at, 43, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`BOX`]: kind, the corners `at - size / 2` and `at + size / 2` (each part of
    /// `size` taken as its length), not turned, the style the call names. A box whose
    /// corners or style aren't finite is left out [tier 1].
    pub(crate) fn box_fn(
        &self,
        m: &mut Module,
        sh: &Shapes,
        most: i32,
    ) -> Result<Function, String> {
        let kind = sh.boxed.clone()?;
        let st = self.client_state(m);
        let mut params = vec![ValTy::F64; 6];
        params.extend(style_params());
        let mut b = FnBuilder::new(BOX, params.clone(), vec![]);
        let v: Vec<_> = (0..params.len()).map(|i| b.param(i)).collect();
        let mut lo = Vec::new();
        let mut hi = Vec::new();
        for k in 0..3 {
            let half = b.set(
                ValTy::F64,
                Expr::Bin(
                    BinOp::Mul,
                    ValTy::F64,
                    l(v[3 + k]),
                    Operand::F64(0.5f64.to_bits()),
                ),
            );
            let half = b.set(ValTy::F64, Expr::Un(UnOp::FAbs, ValTy::F64, l(half)));
            lo.push(b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Sub, ValTy::F64, l(v[k]), l(half)),
            ));
            hi.push(b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Add, ValTy::F64, l(v[k]), l(half)),
            ));
        }
        // The colour's alpha and the width are the style's floats.
        let mut floats = lo.clone();
        floats.extend(&hi);
        floats.extend([v[10], v[12]]);
        let ok = Self::finite(&mut b, &floats);
        let mut turn = Vec::new();
        for x in [0f32, 0.0, 0.0, 1.0] {
            turn.extend(x.to_le_bytes());
        }
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, BOX_POINTS);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(kind)));
                for k in 0..3 {
                    b.store(MemTy::F64, l(at), 1 + 8 * k as u32, l(lo[k]));
                    b.store(MemTy::F64, l(at), 25 + 8 * k as u32, l(hi[k]));
                }
                Self::const_bytes(b, at, 49, &turn);
                Self::style_from(b, at, BOX_BYTES as u32, sh, &v[6..]);
                Self::shape_in(b, st, BOX_BYTES + sh.style.len() as i32);
            });
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`MARKER`]: three lines through `at`, one along each axis, each `size` long in
    /// all (its sign not read), in the style the call names: three shapes and six
    /// line points of the frame's, all three or none. A marker whose place, size or
    /// style isn't finite is left out [tier 1].
    pub(crate) fn marker_fn(&self, m: &mut Module, sh: &Shapes, most: i32) -> Function {
        let st = self.client_state(m);
        // `at`, the colour, `size`, the width and `on_top`, in the prelude's order.
        let mut params = vec![ValTy::F64; 3];
        params.extend([ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::F64]);
        params.push(ValTy::F64);
        params.extend([ValTy::I32, ValTy::F64, ValTy::I32]);
        let mut b = FnBuilder::new(MARKER, params.clone(), vec![]);
        let v: Vec<_> = (0..params.len()).map(|i| b.param(i)).collect();
        let mut style = v[3..8].to_vec();
        style.extend(&v[9..12]);
        let half = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::Mul,
                ValTy::F64,
                l(v[8]),
                Operand::F64(0.5f64.to_bits()),
            ),
        );
        let half = b.set(ValTy::F64, Expr::Un(UnOp::FAbs, ValTy::F64, l(half)));
        let mut ends = Vec::new();
        for &c in &v[..3] {
            let lo = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(c), l(half)));
            let hi = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(c), l(half)));
            ends.push((lo, hi));
        }
        // The colour's alpha and the width are the style's floats.
        let mut floats = v[0..3].to_vec();
        floats.extend(ends.iter().flat_map(|(lo, hi)| [*lo, *hi]));
        floats.extend([v[7], v[10]]);
        let ok = Self::finite(&mut b, &floats);
        let size = LINE_BYTES + sh.style.len() as i32;
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 3, 3 * LINE_POINTS);
            b.if_(l(at), |b| {
                for (k, (lo, hi)) in ends.iter().enumerate() {
                    let off = (size * k as i32) as u32;
                    let mut from = v[0..3].to_vec();
                    let mut to = v[0..3].to_vec();
                    from[k] = *lo;
                    to[k] = *hi;
                    b.store(MemTy::U8, l(at), off, i32c(i32::from(sh.line)));
                    Self::point(b, at, off + 1, sh.at, &from);
                    Self::point(b, at, off + 26, sh.at, &to);
                    Self::style_from(b, at, off + LINE_BYTES as u32, sh, &style);
                }
                Self::shape_in(b, st, 3 * size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// A drawing call's encoder and arguments: the ends that are places pass the
    /// place, the ones anchored at a socket the entity, and the encoder is named by
    /// its ends and its sockets' names (`patina.draw.rope.sa:hand_r`: the first end the
    /// socket `hand_r`, the second a place), each name a constant of the call.
    pub(crate) fn draw_call(
        &self,
        m: &Module,
        member: crate::bindings::ClientMember,
        args: Vec<Operand>,
    ) -> Result<(String, Vec<Operand>), String> {
        use crate::bindings::ClientMember as C;
        let (base, ends) = match member {
            C::Rope => (ROPE, 2),
            C::Line => (LINE, 2),
            C::Ring => (RING, 1),
            C::Text => (TEXT, 1),
            other => return Err(format!("{other:?} draws nothing")),
        };
        // A label's words go first.
        let lead = if base == TEXT { 2 } else { 0 };
        if args.len() < lead + 7 * ends {
            return Err(format!("`{base}` is given {} values", args.len()));
        }
        let mut combo = String::new();
        let mut names = Vec::new();
        let mut out: Vec<Operand> = args[..lead].to_vec();
        let mut args = args;
        // A shape whose style is the one it always had (`.brass`, 2 px, hidden
        // behind the world) is encoded as before; one that names a style passes it
        // [items-screens-1].
        let mut styled = false;
        if base != TEXT && args.len() >= lead + 7 * ends + STYLE_VALUES {
            let at = args.len() - STYLE_VALUES;
            let plain = [
                i32c(0),
                i64c(0),
                i64c(0),
                i64c(0),
                Operand::F64(0),
                i32c(0),
                Operand::F64(0),
                i32c(0),
            ];
            if args[at..] == plain {
                args.truncate(at);
            } else {
                styled = true;
            }
        }
        for k in 0..ends {
            let end = &args[lead + 7 * k..lead + 7 * k + 7];
            if end[0] == i32c(1) {
                let Operand::Data(d) = end[5] else {
                    return Err(format!("`{base}`'s socket is not named by a constant"));
                };
                let name = m
                    .data
                    .get(d.0 as usize)
                    .and_then(|b| String::from_utf8(b.clone()).ok())
                    .ok_or_else(|| format!("`{base}`'s socket name is not text"))?;
                combo.push('s');
                names.push(name);
                out.push(end[4].clone());
            } else {
                combo.push('a');
                out.extend_from_slice(&end[1..4]);
            }
        }
        out.extend_from_slice(&args[lead + 7 * ends..]);
        if styled {
            combo.push('~');
        }
        let name = if names.is_empty() {
            format!("{base}.{combo}")
        } else {
            format!("{base}.{combo}:{}", names.join(","))
        };
        Ok((name, out))
    }

    /// An encoder's name taken apart: its kind, its ends, its sockets' names.
    pub(crate) fn encoder_of(name: &str) -> Option<(&'static str, String, Vec<String>)> {
        let base = [ROPE, LINE, RING, TEXT]
            .into_iter()
            .find(|b| name.strip_prefix(b).is_some_and(|r| r.starts_with('.')))?;
        let rest = &name[base.len() + 1..];
        let (combo, names) = match rest.split_once(':') {
            Some((c, n)) => (c.to_string(), n.split(',').map(str::to_string).collect()),
            None => (rest.to_string(), Vec::new()),
        };
        Some((base, combo, names))
    }

    /// The bytes a socket end writes after its entity: the name's length (LEB128),
    /// the name, and no offset.
    fn socket_tail(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut n = name.len();
        loop {
            let low = (n & 0x7f) as u8;
            n >>= 7;
            out.push(if n == 0 { low } else { low | 0x80 });
            if n == 0 {
                break;
            }
        }
        out.extend(name.as_bytes());
        out.extend([0u8; 12]);
        out
    }

    /// The largest shape an encoder writes: a socket's entity is at most ten bytes.
    pub(crate) fn shape_size(sh: &Shapes, base: &str, combo: &str, names: &[String]) -> i32 {
        let style = sh.style.len() as i32;
        let tail = match base {
            ROPE => 4 + 1,
            RING => 12 + 4 + 1,
            // One line of one run: counts, the words' length and bytes, the run's
            // colour, size, bold and italic; no image, the alignments, the depth.
            TEXT => 2 + 2 + MOST_WORDS + 4 + 3 + 3 + 1 - style,
            _ => 0,
        };
        let mut sockets = names.iter();
        let ends: i32 = combo
            .chars()
            .filter(|c| *c != '~')
            .map(|c| match c {
                's' => {
                    let name = sockets.next().map_or("", String::as_str);
                    1 + 10 + Self::socket_tail(name).len() as i32
                }
                _ => 25,
            })
            .sum();
        1 + ends + tail + style
    }

    /// Store `bytes` at `base + off`: eight at a time, the rest as one more eight
    /// over the end of those (or one at a time when there are fewer than eight).
    fn const_bytes(b: &mut FnBuilder, base: patina_ir::Local, off: u32, bytes: &[u8]) {
        let mut k = 0;
        let word =
            |at: usize| i64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
        while k + 8 <= bytes.len() {
            b.store(MemTy::I64, l(base), off + k as u32, Operand::I64(word(k)));
            k += 8;
        }
        // The last few bytes as one more eight, over some already written (with
        // the same values): one store, not one a byte.
        if k < bytes.len() && bytes.len() >= 8 {
            let at = bytes.len() - 8;
            b.store(MemTy::I64, l(base), off + at as u32, Operand::I64(word(at)));
            return;
        }
        while k < bytes.len() {
            b.store(
                MemTy::U8,
                l(base),
                off + k as u32,
                i32c(i32::from(bytes[k])),
            );
            k += 1;
        }
    }

    /// A drawing call's encoder with an end anchored at a socket (`FramePoint::Socket`:
    /// the entity, the socket's name, no offset). Everything is written at a fixed
    /// place but a socket's entity (LEB128), after which the places count from where
    /// it ended.
    pub(crate) fn anchored_fn(
        &self,
        m: &mut Module,
        sh: &Shapes,
        name: &str,
        most: i32,
    ) -> Result<Function, String> {
        let (base, combo, names) =
            Self::encoder_of(name).ok_or_else(|| format!("`{name}` is no encoder"))?;
        let styled = combo.ends_with('~');
        let combo = combo.trim_end_matches('~').to_string();
        let st = self.client_state(m);
        let mut params = Vec::new();
        for c in combo.chars() {
            if c == 's' {
                params.push(ValTy::I64);
            } else {
                params.extend([ValTy::F64; 3]);
            }
        }
        let tail = match base {
            ROPE => 1,
            RING => 4,
            _ => 0,
        };
        let tail_at = params.len();
        params.extend(std::iter::repeat_n(ValTy::F64, tail));
        let style_at = params.len();
        if styled {
            params.extend(style_params());
        }
        let mut b = FnBuilder::new(name, params.clone(), vec![]);
        let mut vals: Vec<_> = (0..params.len()).map(|i| b.param(i)).collect();
        // A ring's radius and normal, as the engine takes them.
        let drawn = match base {
            RING => {
                let normal = vals[tail_at..tail_at + 3].to_vec();
                let (r, ok) = Self::ring_guard(&mut b, &normal, vals[tail_at + 3]);
                vals[tail_at + 3] = r;
                Some(ok)
            }
            _ => None,
        };
        let floats: Vec<_> = vals
            .iter()
            .zip(&params)
            .filter(|(_, t)| **t == ValTy::F64)
            .map(|(v, _)| *v)
            .collect();
        let ok = Self::finite(&mut b, &floats);
        if let Some(drawn) = drawn {
            b.assign(ok, Expr::Bin(BinOp::And, ValTy::I32, l(ok), l(drawn)));
        }
        let kind = match base {
            ROPE => sh.rope,
            RING => sh.ring,
            _ => sh.line,
        };
        let pts = match base {
            ROPE => ROPE_POINTS,
            RING => RING_POINTS,
            _ => LINE_POINTS,
        };
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, pts);
            b.if_(l(at), |b| {
                // Where the shape is written up to, past each socket's entity.
                let here = at;
                let mut off: u32 = 1;
                // A first end at a socket: the kind and the socket's tag in one store,
                // whose two bytes after are the entity's and its tail's, written next.
                let mut tagged = combo.starts_with('s');
                if tagged {
                    let two = i32::from(kind) | i32::from(sh.socket) << 8;
                    b.store(MemTy::I32, l(here), 0, i32c(two));
                } else {
                    b.store(MemTy::U8, l(here), 0, i32c(i32::from(kind)));
                }
                let mut k = 0;
                let mut sockets = names.iter();
                for c in combo.chars() {
                    if c == 's' {
                        let entity = vals[k];
                        k += 1;
                        if !std::mem::take(&mut tagged) {
                            b.store(MemTy::U8, l(here), off, i32c(i32::from(sh.socket)));
                        }
                        off += 1;
                        // The entity, a LEB128 `u64`, at `here + off`; `here` moves past
                        // each byte, so what follows counts from its end. Each byte is
                        // the value's low byte with the top bit set when more follow (a
                        // byte store keeps only the low eight bits), and the entity's
                        // own parameter is shifted down as it goes.
                        b.loop_(|b| {
                            let more = b.set(
                                ValTy::I32,
                                Expr::Bin(BinOp::GeU, ValTy::I64, l(entity), Operand::I64(0x80)),
                            );
                            let low = b.un(UnOp::Wrap, ValTy::I64, l(entity));
                            let flag = b.bin32(BinOp::Shl, l(more), i32c(7));
                            let byte = b.bin32(BinOp::Or, l(low), l(flag));
                            b.store(MemTy::U8, l(here), off, l(byte));
                            b.assign(here, Expr::Bin(BinOp::Add, ValTy::I32, l(here), i32c(1)));
                            b.assign(
                                entity,
                                Expr::Bin(BinOp::ShrU, ValTy::I64, l(entity), Operand::I64(7)),
                            );
                            b.emit(Inst::BrIf(l(more), 0));
                        });
                        let rest = Self::socket_tail(sockets.next().map_or("", String::as_str));
                        Self::const_bytes(b, here, off, &rest);
                        off += rest.len() as u32;
                    } else {
                        b.store(MemTy::U8, l(here), off, i32c(i32::from(sh.at)));
                        for j in 0..3 {
                            b.store(MemTy::F64, l(here), off + 1 + 8 * j as u32, l(vals[k + j]));
                        }
                        k += 3;
                        off += 25;
                    }
                }
                match base {
                    ROPE => {
                        Self::f32_at(b, here, off, l(vals[k]));
                        b.store(MemTy::U8, l(here), off + 4, i32c(ROPE_SEGMENTS));
                        off += 5;
                    }
                    RING => {
                        for j in 0..4 {
                            Self::f32_at(b, here, off + 4 * j as u32, l(vals[k + j]));
                        }
                        b.store(MemTy::U8, l(here), off + 16, i32c(RING_SEGMENTS));
                        off += 17;
                    }
                    _ => {}
                }
                if styled {
                    Self::style_from(b, here, off, sh, &vals[style_at..]);
                } else {
                    Self::const_bytes(b, here, off, &sh.style);
                }
                off += sh.style.len() as u32;
                // The buffer's bytes now end at `here + off`, two past its count.
                let end = b.bin32(BinOp::Add, l(here), i32c(off as i32 - 2));
                let len = b.bin32(BinOp::Sub, l(end), Operand::Global(st.buf));
                b.emit(Inst::SetGlobal(st.len, l(len)));
            });
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The frame's label count, made the first time client code draws words.
    pub(crate) fn labels_global(&self, m: &mut Module) -> GlobalId {
        *self.labels.borrow_mut().get_or_insert_with(|| m.global(0))
    }

    /// The 11 bytes of a style a call names, at `here + off`: the colour as
    /// `Srgba8` ([`COLOUR`]), no fill, the width (2 px when none; held from 0.5 to
    /// 64), and the depth (`Always` on top, else `Occluded`) [items-screens-1].
    fn style_from(
        b: &mut FnBuilder,
        here: patina_ir::Local,
        off: u32,
        sh: &Shapes,
        v: &[patina_ir::Local],
    ) {
        b.store(MemTy::U8, l(here), off, i32c(i32::from(sh.srgba)));
        let rgba = b.call_fn(
            COLOUR,
            vec![l(v[0]), l(v[1]), l(v[2]), l(v[3]), l(v[4])],
            &[ValTy::I32],
        )[0];
        b.store(MemTy::I32, l(here), off + 1, l(rgba));
        b.store(MemTy::U8, l(here), off + 5, i32c(0));
        let w = b.set(ValTy::F64, Expr::Op(Operand::F64(2f64.to_bits())));
        b.if_(l(v[5]), |b| {
            b.assign(w, Expr::Op(l(v[6])));
            let low = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::F64, l(w), Operand::F64(0.5f64.to_bits())),
            );
            b.if_(l(low), |b| {
                b.assign(w, Expr::Op(Operand::F64(0.5f64.to_bits())))
            });
            let high = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::GtS, ValTy::F64, l(w), Operand::F64(64f64.to_bits())),
            );
            b.if_(l(high), |b| {
                b.assign(w, Expr::Op(Operand::F64(64f64.to_bits())))
            });
        });
        Self::f32_at(b, here, off + 6, l(w));
        let depth = b.set(ValTy::I32, Expr::Op(i32c(i32::from(sh.occluded))));
        b.if_(l(v[7]), |b| {
            b.assign(depth, Expr::Op(i32c(i32::from(sh.always))))
        });
        b.store(MemTy::U8, l(here), off + 10, l(depth));
    }

    /// [`COLOUR`]: a named case's sRGB from a table, or `rgb`'s parts held from 0 to
    /// 255 and its alpha from 0 to 1; packed little-endian, red first.
    pub(crate) fn colour_fn(&self, m: &mut Module) -> Function {
        let mut table = Vec::new();
        for [r, g, bl] in NAMED {
            table.extend([r, g, bl, 0xff]);
        }
        let data = m.data(table);
        let mut b = FnBuilder::new(
            COLOUR,
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::F64],
            vec![ValTy::I32],
        );
        let case = b.param(0);
        let named = b.bin32(BinOp::LtU, l(case), i32c(NAMED.len() as i32));
        b.if_(l(named), |b| {
            let at = b.bin32(BinOp::Mul, l(case), i32c(4));
            let at = b.bin32(BinOp::Add, l(at), Operand::Data(data));
            let v = b.load(MemTy::I32, l(at), 0);
            b.ret(vec![l(v)]);
        });
        let held = |b: &mut FnBuilder, v: Operand| {
            let x = b.set(ValTy::I64, Expr::Op(v));
            let low = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I64, l(x), Operand::I64(0)),
            );
            b.if_(l(low), |b| b.assign(x, Expr::Op(Operand::I64(0))));
            let high = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::GtS, ValTy::I64, l(x), Operand::I64(255)),
            );
            b.if_(l(high), |b| b.assign(x, Expr::Op(Operand::I64(255))));
            b.un(UnOp::Wrap, ValTy::I64, l(x))
        };
        let (p1, p2, p3) = (b.param(1), b.param(2), b.param(3));
        let r = held(&mut b, l(p1));
        let g2 = held(&mut b, l(p2));
        let bl = held(&mut b, l(p3));
        let a = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::Mul,
                ValTy::F64,
                l(b.param(4)),
                Operand::F64(255f64.to_bits()),
            ),
        );
        let a = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::Add, ValTy::F64, l(a), Operand::F64(0.5f64.to_bits())),
        );
        let a = b.un(UnOp::F64ToI64, ValTy::F64, l(a));
        let a = held(&mut b, l(a));
        let g8 = b.bin32(BinOp::Shl, l(g2), i32c(8));
        let b16 = b.bin32(BinOp::Shl, l(bl), i32c(16));
        let a24 = b.bin32(BinOp::Shl, l(a), i32c(24));
        let rg = b.bin32(BinOp::Or, l(r), l(g8));
        let rgb = b.bin32(BinOp::Or, l(rg), l(b16));
        let rgba = b.bin32(BinOp::Or, l(rgb), l(a24));
        b.ret(vec![l(rgba)]);
        b.finish()
    }

    /// The engine's label as this compiler writes it: `FrameShape::Label`'s index,
    /// `LabelSize`'s small, body and large, and the centred alignment's and the
    /// image-left placement's indexes; checked against the engine's schemas.
    fn label_layout(&self) -> Result<(u8, [u8; 3], u8, u8), String> {
        let s = &self.bundle.schemas;
        let names = |ty: &str| -> Result<Vec<String>, String> {
            Ok(s.fields(ty)?.iter().map(|f| f.name.clone()).collect())
        };
        let want = |ty: &str, have: Vec<String>, want: &[&str]| -> Result<(), String> {
            if have != want {
                return Err(format!(
                    "the engine's `{ty}` is {have:?}, which this compiler does not draw"
                ));
            }
            Ok(())
        };
        let label = s.variant("FrameShape", "Label")?;
        let fields: Vec<String> = match &label.payload {
            Payload::Struct(f) => f.iter().map(|f| f.name.clone()).collect(),
            _ => Vec::new(),
        };
        want("FrameShape::Label", fields, &["at", "document", "depth"])?;
        want(
            "LabelDocument",
            names("LabelDocument")?,
            &["lines", "image", "text_align", "image_placement"],
        )?;
        want("LabelLine", names("LabelLine")?, &["runs"])?;
        want(
            "LabelRun",
            names("LabelRun")?,
            &["text", "color", "size", "bold", "italic"],
        )?;
        let index = |ty: &str, case: &str| -> Result<u8, String> {
            u8::try_from(s.variant(ty, case)?.index)
                .ok()
                .filter(|i| *i < 128)
                .ok_or_else(|| format!("`{ty}::{case}`'s index is past one byte"))
        };
        Ok((
            index("FrameShape", "Label")?,
            [
                index("LabelSize", "small")?,
                index("LabelSize", "body")?,
                index("LabelSize", "large")?,
            ],
            index("LabelTextAlign", "center")?,
            index("LabelImagePlacement", "left")?,
        ))
    }

    /// [`TEXT`]'s encoder `name` (`patina.draw.text.a`, or `.s:hand_r` at a
    /// socket): one label of one line of one run, the words as written. Words past
    /// [`MOST_WORDS`] bytes, a place that isn't finite, and a frame's label past
    /// [`MOST_LABELS`] are left out [items-screens-1].
    pub(crate) fn text_fn(
        &self,
        m: &mut Module,
        sh: &Shapes,
        name: &str,
        most: i32,
    ) -> Result<Function, String> {
        let (_, combo, names) =
            Self::encoder_of(name).ok_or_else(|| format!("`{name}` is no encoder"))?;
        let (kind, sizes, centre, left) = self.label_layout()?;
        let st = self.client_state(m);
        let labels = self.labels_global(m);
        let socket = combo.starts_with('s');
        let mut params = vec![ValTy::I32, ValTy::I32];
        if socket {
            params.push(ValTy::I64);
        } else {
            params.extend([ValTy::F64; 3]);
        }
        let style_at = params.len();
        params.extend([
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I64,
            ValTy::F64,
            ValTy::I32,
            ValTy::I32,
        ]);
        let mut b = FnBuilder::new(name, params.clone(), vec![]);
        let vals: Vec<_> = (0..params.len()).map(|i| b.param(i)).collect();
        let (words, len) = (vals[0], vals[1]);
        let long = b.bin32(BinOp::LtU, i32c(MOST_WORDS), l(len));
        b.if_(l(long), |b| b.ret(vec![]));
        let full = b.bin32(BinOp::GeS, Operand::Global(labels), i32c(MOST_LABELS));
        b.if_(l(full), |b| b.ret(vec![]));
        let floats: Vec<_> = vals
            .iter()
            .zip(&params)
            .filter(|(_, t)| **t == ValTy::F64)
            .map(|(v, _)| *v)
            .collect();
        let ok = Self::finite(&mut b, &floats);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, most, 1, 0);
            b.if_(l(at), |b| {
                let here = b.set(ValTy::I32, Expr::Op(l(at)));
                b.store(MemTy::U8, l(here), 0, i32c(i32::from(kind)));
                let mut off: u32 = 1;
                if socket {
                    b.store(MemTy::U8, l(here), off, i32c(i32::from(sh.socket)));
                    off += 1;
                    b.assign(
                        here,
                        Expr::Bin(BinOp::Add, ValTy::I32, l(here), i32c(off as i32)),
                    );
                    off = 0;
                    leb_u64(b, here, vals[2]);
                    let rest = Self::socket_tail(names.first().map_or("", String::as_str));
                    Self::const_bytes(b, here, off, &rest);
                    off += rest.len() as u32;
                } else {
                    b.store(MemTy::U8, l(here), off, i32c(i32::from(sh.at)));
                    for j in 0..3 {
                        b.store(
                            MemTy::F64,
                            l(here),
                            off + 1 + 8 * j as u32,
                            l(vals[2 + j as usize]),
                        );
                    }
                    off += 25;
                }
                // One line of one run; the words' length (LEB128) and bytes.
                b.store(MemTy::U8, l(here), off, i32c(1));
                b.store(MemTy::U8, l(here), off + 1, i32c(1));
                b.assign(
                    here,
                    Expr::Bin(BinOp::Add, ValTy::I32, l(here), i32c(off as i32 + 2)),
                );
                let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
                leb_u64(b, here, n64);
                b.emit(Inst::Copy {
                    dst: l(here),
                    src: l(words),
                    len: l(len),
                });
                b.assign(here, Expr::Bin(BinOp::Add, ValTy::I32, l(here), l(len)));
                let v = &vals[style_at..];
                let rgba = b.call_fn(
                    COLOUR,
                    vec![l(v[0]), l(v[1]), l(v[2]), l(v[3]), l(v[4])],
                    &[ValTy::I32],
                )[0];
                b.store(MemTy::I32, l(here), 0, l(rgba));
                // `TextSize`'s case is the engine's size, by the table.
                let size = b.set(ValTy::I32, Expr::Op(i32c(i32::from(sizes[1]))));
                for (case, index) in sizes.iter().enumerate() {
                    let is = b.bin32(BinOp::Eq, l(v[5]), i32c(case as i32));
                    b.if_(l(is), |b| b.assign(size, Expr::Op(i32c(i32::from(*index)))));
                }
                b.store(MemTy::U8, l(here), 4, l(size));
                // Not bold, not italic; no image; centred; the image's place.
                Self::const_bytes(b, here, 5, &[0, 0, 0, centre, left]);
                let depth = b.set(ValTy::I32, Expr::Op(i32c(i32::from(sh.occluded))));
                b.if_(l(v[6]), |b| {
                    b.assign(depth, Expr::Op(i32c(i32::from(sh.always))))
                });
                b.store(MemTy::U8, l(here), 10, l(depth));
                let end = b.bin32(BinOp::Add, l(here), i32c(11));
                let size = b.bin32(BinOp::Sub, l(end), l(at));
                let total = b.set(ValTy::I32, g(st.len));
                let total = b.bin32(BinOp::Add, l(total), l(size));
                b.emit(Inst::SetGlobal(st.len, l(total)));
                let n = b.bin32(BinOp::Add, Operand::Global(labels), i32c(1));
                b.emit(Inst::SetGlobal(labels, l(n)));
            });
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`CUE`]: client code's `play_cue`, a sound at the place on this machine only
    /// (`local-cues.play-sound`, volume and pitch 1), giving the cue's id, which
    /// `stop` takes. A refused one (another mod's sound, past 32 a frame) plays
    /// nothing, and its id is 0, a `Cue?`'s none [items-screens-1; tags-and-cues].
    pub(crate) fn cue_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.host_fn("Client", "play_sound")?;
        let (play, sig) = self.import(m, &iface, &func)?;
        let mut b = FnBuilder::new(
            CUE,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
            ],
            vec![ValTy::I64],
        );
        let one = Operand::F32(1f32.to_bits());
        let args = vec![
            l(b.param(2)),
            l(b.param(3)),
            i32c(1),
            l(b.param(4)),
            l(b.param(5)),
            l(b.param(6)),
            one.clone(),
            one,
        ];
        self.checked(&sig, &args, &b)?;
        let id = b.call(play, args, &[ValTy::I64]);
        b.ret(vec![l(id[0])]);
        Ok(b.finish())
    }

    /// [`STOP_CUE`]: `local-cues.stop` of the cue. One that ended, or was never played
    /// (0), stops nothing [P6; tags-and-cues].
    pub(crate) fn stop_cue_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.host_fn("Client", "stop_cue")?;
        let (stop, sig) = self.import(m, &iface, &func)?;
        let mut b = FnBuilder::new(STOP_CUE, vec![ValTy::I64], vec![]);
        let args = vec![l(b.param(0))];
        self.checked(&sig, &args, &b)?;
        b.call(stop, args, &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`PARTICLES`]: `local-cues.play-fx` of the effect at the place, facing
    /// `facing` (none: up), at `scale` (none: 1), giving the cue's id. A scale that
    /// isn't above zero, or an effect the machine lacks, plays nothing (id 0)
    /// [items-screens-1; tags-and-cues].
    pub(crate) fn particles_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.host_fn("Client", "play_fx")?;
        let (play, sig) = self.import(m, &iface, &func)?;
        let mut b = FnBuilder::new(
            PARTICLES,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
                ValTy::F64,
            ],
            vec![ValTy::I64],
        );
        let scale = b.set(ValTy::F64, Expr::Op(Operand::F64(1f64.to_bits())));
        b.if_(l(b.param(11)), |b| {
            b.assign(scale, Expr::Op(l(b.param(12))))
        });
        let f32_of = |b: &mut FnBuilder, v: Operand| b.un(UnOp::F64ToF32, ValTy::F64, v);
        let s32 = f32_of(&mut b, l(scale));
        let (p8, p9, p10) = (b.param(8), b.param(9), b.param(10));
        let dx = f32_of(&mut b, l(p8));
        let dy = f32_of(&mut b, l(p9));
        let dz = f32_of(&mut b, l(p10));
        let args = vec![
            l(b.param(2)),
            l(b.param(3)),
            l(b.param(4)),
            l(b.param(5)),
            l(b.param(6)),
            l(b.param(7)),
            l(dx),
            l(dy),
            l(dz),
            l(s32),
        ];
        self.checked(&sig, &args, &b)?;
        let id = b.call(play, args, &[ValTy::I64]);
        b.ret(vec![l(id[0])]);
        Ok(b.finish())
    }

    /// [`SHAKE`]: `camera.add-shake` with the strength in degrees (held to 0..10),
    /// the time (held to 10 s; none at or under zero), the rate (15 Hz when none;
    /// held to 1..60) and, at a place, its reach (16 m when none). A refused shake
    /// is silent [items-screens-1].
    pub(crate) fn shake_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.host_fn("Client", "add_shake")?;
        let (add, sig) = self.import(m, &iface, &func)?;
        let ty = self.types.param_of(&iface, &func, "s")?;
        let flat = self.types.flat(&ty)?;
        let want = [
            ValTy::F32,
            ValTy::F32,
            ValTy::F32,
            ValTy::I32,
            ValTy::F64,
            ValTy::F64,
            ValTy::F64,
            ValTy::F32,
        ];
        if flat != want {
            return Err(format!(
                "the engine's camera shake is {flat:?}, which this compiler does not shake"
            ));
        }
        let ret = self.types.result_of(&iface, &func)?;
        let mut b = FnBuilder::new(
            SHAKE,
            vec![
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
                ValTy::F64,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
                ValTy::F64,
            ],
            vec![],
        );
        let held = |b: &mut FnBuilder, v: Operand, lo: f64, hi: f64| {
            let x = b.set(ValTy::F64, Expr::Op(v));
            let low = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::F64, l(x), Operand::F64(lo.to_bits())),
            );
            b.if_(l(low), |b| {
                b.assign(x, Expr::Op(Operand::F64(lo.to_bits())))
            });
            let high = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::GtS, ValTy::F64, l(x), Operand::F64(hi.to_bits())),
            );
            b.if_(l(high), |b| {
                b.assign(x, Expr::Op(Operand::F64(hi.to_bits())))
            });
            x
        };
        let deg = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::Mul,
                ValTy::F64,
                l(b.param(0)),
                Operand::F64((180.0 / std::f64::consts::PI).to_bits()),
            ),
        );
        let amp = held(&mut b, l(deg), 0.0, 10.0);
        let none = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::LeS, ValTy::F64, l(b.param(1)), Operand::F64(0)),
        );
        b.if_(l(none), |b| b.ret(vec![]));
        let for_ = b.param(1);
        let dur = held(&mut b, l(for_), 0.0, 10.0);
        let rate = b.set(ValTy::F64, Expr::Op(Operand::F64(15f64.to_bits())));
        b.if_(l(b.param(2)), |b| b.assign(rate, Expr::Op(l(b.param(3)))));
        let rate = held(&mut b, l(rate), 1.0, 60.0);
        let reach = b.set(ValTy::F64, Expr::Op(Operand::F64(16f64.to_bits())));
        b.if_(l(b.param(8)), |b| b.assign(reach, Expr::Op(l(b.param(9)))));
        let reach = held(&mut b, l(reach), 0.01, 1.0e6);
        let f32_of = |b: &mut FnBuilder, v: Operand| b.un(UnOp::F64ToF32, ValTy::F64, v);
        let (a32, r32, d32, reach32) = (
            f32_of(&mut b, l(amp)),
            f32_of(&mut b, l(rate)),
            f32_of(&mut b, l(dur)),
            f32_of(&mut b, l(reach)),
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(a32),
            l(r32),
            l(d32),
            l(b.param(4)),
            l(b.param(5)),
            l(b.param(6)),
            l(b.param(7)),
            l(reach32),
            l(rp),
        ];
        // A refusal (another mod controls the camera, the shake is past what it
        // takes) is silent: a shake is a look.
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: add,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`DRAWN`]`(entity) -> x y z`: where `entity` is drawn this frame, its model's
    /// root as `model-pose.frame-of` answers it on a client [D2]. An entity this
    /// machine doesn't draw (out of view, or with no model) has no place here: the
    /// read marks the run faulted, as `me` before a body does, and the run ends
    /// quietly for that entity this frame.
    pub(crate) fn drawn_fn(&self, m: &mut Module) -> Result<Function, String> {
        let st = self.client_state(m);
        let (iface, frame_of) = self.host_fn("Entity", "frame_of")?;
        let (call, sig) = self.import(m, &iface, &frame_of)?;
        let ret = self.types.result_of(&iface, &frame_of)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("`model-pose.frame-of` answers nothing")?;
        let (pose_at, _) = self.types.option_payload(&ok)?;
        let kind = self.types.param_of(&iface, &frame_of, "kind")?;
        let root = self.types.case(&kind, "root")? as i32;
        let mut b = FnBuilder::new(
            DRAWN,
            vec![ValTy::I64],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let out = Operand::Data(m.data(vec![0u8; self.types.size(&ret).max(8) as usize]));
        let args = vec![l(b.param(0)), i32c(root), i32c(0), i32c(0), out.clone()];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, out.clone(), 0);
        let some = b.load(MemTy::U8, out.clone(), po);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        let found = b.bin32(BinOp::And, l(ok), l(some));
        let none = b.un(UnOp::Eqz, ValTy::I32, l(found));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            let zero = Operand::F64(0f64.to_bits());
            b.ret(vec![zero.clone(), zero.clone(), zero]);
        });
        let place: Vec<_> = (0..3)
            .map(|k| b.load(MemTy::F64, out.clone(), po + pose_at + 8 * k as u32))
            .collect();
        b.ret(place.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// `component-reads.read(entity, key)` into `rp`: whether it answered bytes, and
    /// where they are.
    fn read_component(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        entity: Operand,
        key: &str,
    ) -> Result<(patina_ir::Local, patina_ir::Local, patina_ir::Local), String> {
        let iface = format!("manifold:ecs/component-reads@{}", self.resolved.version);
        let (read, sig) = self.import(m, &iface, "read")?;
        let ret = self.types.result_of(&iface, "read")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("`component-reads.read` answers nothing")?)?;
        let (k, kn) = Self::text(m, key);
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![entity, k, kn, l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        let fine = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        let some = b.load(MemTy::U8, l(rp), po);
        let has = b.bin32(BinOp::And, l(fine), l(some));
        let p = b.load(MemTy::I32, l(rp), po + opt_po);
        let n = b.load(MemTy::I32, l(rp), po + opt_po + 4);
        Ok((has, p, n))
    }

    /// [`CARRIER`]`(scope) -> handle id`: the carrier this machine holds of its world
    /// ([`SCOPE_WORLD`]), realm or experience, found by the engine's marker, whose
    /// bytes begin with the scope's case [D3]. The engine sends a player only its own
    /// world's, realm's and experience's. On an entity the handle is its id too. None
    /// yet (the carrier hasn't come): the run ends quietly, as `me` before a body.
    pub(crate) fn carrier_fn(&self, m: &mut Module) -> Result<Function, String> {
        let st = self.client_state(m);
        let iface = format!("manifold:ecs/component-reads@{}", self.resolved.version);
        let (ents, sig) = self.import(m, &iface, "entities")?;
        let ret = self.types.result_of(&iface, "entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(CARRIER, vec![ValTy::I32], vec![ValTy::I64, ValTy::I64]);
        let scope = b.param(0);
        let (k, kn) = Self::text(m, SCOPE_CARRIER);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![k, kn, l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: ents,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        let fine = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        let mut failure = Ok(());
        b.if_(l(fine), |b| {
            let at = b.load(MemTy::I32, l(rp), po);
            let n = b.load(MemTy::I32, l(rp), po + 4);
            let size = b.bin32(BinOp::Mul, l(n), i32c(8));
            let end = b.bin32(BinOp::Add, l(at), l(size));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(at), l(end));
                b.emit(Inst::BrIf(l(done), 1));
                let h = b.load(MemTy::I64, l(at), 0);
                b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
                match self.read_component(m, b, l(h), SCOPE_CARRIER) {
                    Ok((has, p, n)) => {
                        let some = b.bin32(BinOp::Ne, l(n), i32c(0));
                        let read = b.bin32(BinOp::And, l(has), l(some));
                        b.if_(l(read), |b| {
                            let case = b.load(MemTy::U8, l(p), 0);
                            let it = b.bin32(BinOp::Eq, l(case), l(scope));
                            b.if_(l(it), |b| b.ret(vec![l(h), l(h)]));
                        });
                    }
                    Err(e) => failure = Err(e),
                }
                b.emit(Inst::Br(0));
            });
        });
        failure?;
        b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
        b.ret(vec![i64c(0), i64c(0)]);
        Ok(b.finish())
    }

    /// [`patina_ir::REMOTE_PART`]`<c>.<kind>(handle) -> frame`: component `c`'s part
    /// `kind` (`sync`, `owner` or `settings`) on another entity, as this machine
    /// holds it, decoded into a fresh frame of `c` [D3]. Not held (out of view,
    /// without the component, another player's owner's part): the run ends
    /// quietly, as `me` before a body.
    pub(crate) fn remote_part_fn(
        &self,
        m: &mut Module,
        c: usize,
        kind: &str,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        use patina_sema::Audience;
        let st = self.client_state(m);
        let fr = frames
            .get(c)
            .ok_or("client code reads a component with no frame")?;
        let part = fr
            .parts
            .iter()
            .find(|p| match kind {
                "settings" => p.settings,
                "owner" => !p.settings && p.audience == Audience::Owner,
                _ => !p.settings && p.audience == Audience::Public,
            })
            .ok_or_else(|| format!("`{}` has no {kind} part", fr.component.name))?;
        let mut b = FnBuilder::new(
            patina_ir::remote_part_name(c as u16, kind),
            vec![ValTy::I64],
            vec![ValTy::I32],
        );
        let handle = l(b.param(0));
        let (has, p, n) = self.read_component(m, &mut b, handle, &part.key(self.key_ns))?;
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(absent), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![i32c(0)]);
        });
        let frame = Self::alloc(&mut b, fr.layout.size.max(patina_ir::frame::SLOT), 8);
        b.emit(Inst::Zero {
            dst: l(frame),
            len: i32c(fr.layout.size.max(patina_ir::frame::SLOT) as i32),
        });
        b.call_fn(
            &crate::glue::decode_name(self.key_ns, part),
            vec![l(p), l(n), l(frame)],
            &[],
        );
        b.ret(vec![l(frame)]);
        Ok(b.finish())
    }

    /// [`SOCKET`]`(entity, key, len) -> x y z`: where the socket named by the key's
    /// name is in the pose drawn this frame; else the root's place; else the origin.
    pub(crate) fn socket_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, frame_of) = self.host_fn("Entity", "frame_of")?;
        let (call, sig) = self.import(m, &iface, &frame_of)?;
        let ret = self.types.result_of(&iface, &frame_of)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("`model-pose.frame-of` answers nothing")?;
        // The pose's place: its first field, three `f64`s.
        let (pose_at, _) = self.types.option_payload(&ok)?;
        let kind = self.types.param_of(&iface, &frame_of, "kind")?;
        let socket = self.types.case(&kind, "socket")? as i32;
        let root = self.types.case(&kind, "root")? as i32;
        let mut b = FnBuilder::new(
            SOCKET,
            vec![ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let (entity, key, len) = (b.param(0), b.param(1), b.param(2));
        // The key's name: what follows its `:`.
        let name = b.set(ValTy::I32, Expr::Op(l(key)));
        let left = b.set(ValTy::I32, Expr::Op(l(len)));
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(k), l(len));
            b.emit(Inst::BrIf(l(done), 1));
            let p = b.bin32(BinOp::Add, l(key), l(k));
            let c = b.load(MemTy::U8, l(p), 0);
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            let colon = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b':')));
            b.if_(l(colon), |b| {
                b.assign(name, Expr::Bin(BinOp::Add, ValTy::I32, l(key), l(k)));
                b.assign(left, Expr::Bin(BinOp::Sub, ValTy::I32, l(len), l(k)));
            });
            b.emit(Inst::Br(0));
        });
        // Its own answer area: a pose is larger than the shared one.
        let out = Operand::Data(m.data(vec![0u8; self.types.size(&ret).max(8) as usize]));
        let mut asked = Vec::new();
        for (kind, at, n) in [(socket, l(name), l(left)), (root, i32c(0), i32c(0))] {
            let args = vec![l(entity), i32c(kind), at, n, out.clone()];
            self.checked_read(&sig, &args, &b)?;
            asked.push(args);
        }
        let mut place = Vec::new();
        for _ in 0..3 {
            place.push(b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits()))));
        }
        b.block_(|b| {
            for args in asked {
                b.emit(Inst::Call {
                    callee: call.clone(),
                    args,
                    results: vec![],
                });
                let failed = b.load(MemTy::U8, out.clone(), 0);
                let some = b.load(MemTy::U8, out.clone(), po);
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                let found = b.bin32(BinOp::And, l(ok), l(some));
                b.if_(l(found), |b| {
                    for (k, p) in place.iter().enumerate() {
                        let v = b.load(MemTy::F64, out.clone(), po + pose_at + 8 * k as u32);
                        b.assign(*p, Expr::Op(l(v)));
                    }
                    b.emit(Inst::Br(1));
                });
            }
        });
        b.ret(place.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// [`FRAME_FN`]`(bundle)`: every client component's `on frame` on each entity
    /// that carries it, then one `draw-frame` with what they drew.
    pub(crate) fn frame_system(
        &self,
        m: &mut Module,
        runs: &[FrameRun<'_>],
        frames: &[Frame<'_>],
        dt: bool,
    ) -> Result<Function, String> {
        let st = self.client_state(m);
        let bundle_if = self.iface("manifold:ecs/resource-bundle");
        const QUERY: &str = "[method]resource-bundle-handle.query-entities";
        let (query, query_sig) = self.import(m, &bundle_if, QUERY)?;
        let (overlay, draw_frame) = self.host_fn("Client", "draw_frame")?;
        let (draw, draw_sig) = self.import(m, &overlay, &draw_frame)?;
        let draw_ret = self.types.result_of(&overlay, &draw_frame)?;

        let mut b = FnBuilder::new(FRAME_FN, vec![ValTy::I32], vec![]);
        let bundle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        b.emit(Inst::SetGlobal(st.buf, i32c(0)));
        b.emit(Inst::SetGlobal(st.len, i32c(0)));
        b.emit(Inst::SetGlobal(st.count, i32c(0)));
        b.emit(Inst::SetGlobal(st.points, i32c(0)));
        let labels = *self.labels.borrow();
        if let Some(n) = labels {
            b.emit(Inst::SetGlobal(n, i32c(0)));
        }
        if dt {
            self.read_dt(&mut b, m, l(bundle), st)?;
        }
        // `on device_changed(to:)`: the device looked at once a frame, its handlers
        // run only on a frame it changed [tier 1].
        let device = if runs.iter().any(|r| r.handler.event == DEVICE_CHANGED_EVENT) {
            let f = self.device_changed_fn(m)?;
            crate::glue::add_once(m, f);
            let r = b.call_fn(DEVICE_CHANGED, vec![], &[ValTy::I32, ValTy::I32]);
            Some((r[0], r[1]))
        } else {
            None
        };
        let list = Self::answer_area(m, 8);
        for run in runs {
            let heard = (run.handler.event == DEVICE_CHANGED_EVENT)
                .then_some(device)
                .flatten();
            let fr = &frames[run.component];
            // What the run reads and may write back: what its body touches.
            let touch = crate::frames::Touch::client(frames, &run.reach, run.access);
            let has_vars = touch.writes[run.component] != 0;
            if has_vars {
                let f = self.client_flush_fn(m, frames, run.component)?;
                crate::glue::add_once(m, f);
            }
            let part = fr.parts[0].key(self.key_ns);
            let args = vec![
                l(bundle),
                i64c(crate::decls::type_id(&part) as i64),
                list.clone(),
            ];
            self.checked_read(&query_sig, &args, &b)?;
            // A change's handlers ask for no entities on a frame it didn't change.
            if let Some((changed, _)) = heard {
                b.if_(l(changed), |b| {
                    b.emit(Inst::Call {
                        callee: query.clone(),
                        args,
                        results: vec![],
                    });
                });
            } else {
                b.emit(Inst::Call {
                    callee: query.clone(),
                    args,
                    results: vec![],
                });
            }
            let at = b.load(MemTy::I32, list.clone(), 0);
            let n = b.load(MemTy::I32, list.clone(), 4);
            if let Some((changed, _)) = heard {
                b.assign(n, Expr::Bin(BinOp::Mul, ValTy::I32, l(n), l(changed)));
            }
            let end = b.bin32(BinOp::Mul, l(n), i32c(8));
            let end = b.bin32(BinOp::Add, l(at), l(end));
            let mut failure: Result<(), String> = Ok(());
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(at), l(end));
                b.emit(Inst::BrIf(l(done), 1));
                let entity = b.load(MemTy::I64, l(at), 0);
                b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
                b.block_(|b| {
                    // What it needs is on the entity, as this machine has it: its
                    // synced part.
                    for &c in run.reach.iter().skip(1) {
                        let Some(p) = frames[c]
                            .parts
                            .iter()
                            .find(|p| !p.settings && p.audience == patina_sema::Audience::Public)
                        else {
                            continue;
                        };
                        match self.read_type(
                            b,
                            m,
                            l(bundle),
                            l(entity),
                            crate::decls::type_id(&p.key(self.key_ns)),
                        ) {
                            Ok((has, _, _)) => {
                                let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
                                b.emit(Inst::BrIf(l(absent), 0));
                            }
                            Err(e) => failure = Err(e),
                        }
                    }
                    let ctx = self.open_frames_touching(
                        b,
                        frames,
                        &run.reach,
                        &touch,
                        l(bundle),
                        l(entity),
                    );
                    let len = b.set(ValTy::I32, g(st.len));
                    let count = b.set(ValTy::I32, g(st.count));
                    let points = b.set(ValTy::I32, g(st.points));
                    let drawn = labels.map(|n| b.set(ValTy::I32, Expr::Op(Operand::Global(n))));
                    b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
                    // On a client an entity is known by this machine's handle: its
                    // lasting id is not sent, so client code's id is the handle too
                    // (`entity == me` compares them).
                    let mut args = vec![l(ctx), l(entity), l(entity)];
                    // The frame's `dt`, or the device a change is to.
                    if !run.handler.params.is_empty() {
                        match heard {
                            Some((_, to)) => args.push(l(to)),
                            None => {
                                let bits = b.set(ValTy::I32, g(st.dt));
                                args.push(l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits))));
                            }
                        }
                    }
                    b.call_fn(&run.handler.qualified, args, &[]);
                    let faulted = b.set(ValTy::I32, g(st.faulted));
                    // A faulted run's shapes are dropped and its vars left as they
                    // were; a run that ended writes back the vars it changed.
                    b.if_else(
                        l(faulted),
                        |b| {
                            b.emit(Inst::SetGlobal(st.len, l(len)));
                            b.emit(Inst::SetGlobal(st.count, l(count)));
                            b.emit(Inst::SetGlobal(st.points, l(points)));
                            if let (Some(n), Some(d)) = (labels, drawn) {
                                b.emit(Inst::SetGlobal(n, l(d)));
                            }
                        },
                        |b| {
                            // Its own vars, written back when they changed; nothing
                            // of what the server sends.
                            if has_vars {
                                b.call_fn(
                                    &crate::frames::client_flush_name(run.component),
                                    vec![l(ctx)],
                                    &[],
                                );
                            }
                        },
                    );
                });
                b.emit(Inst::Br(0));
            });
            failure?;
        }
        // One call with every shape, its count in front.
        let count = b.set(ValTy::I32, g(st.count));
        b.if_(l(count), |b| {
            let buf = b.set(ValTy::I32, g(st.buf));
            let len = b.set(ValTy::I32, g(st.len));
            let ptr = b.set(ValTy::I32, Expr::Op(l(buf)));
            let total = b.set(ValTy::I32, Expr::Op(l(len)));
            let small = b.bin32(BinOp::LtS, l(count), i32c(128));
            b.if_else(
                l(small),
                |b| {
                    b.store(MemTy::U8, l(buf), 1, l(count));
                    b.assign(ptr, Expr::Bin(BinOp::Add, ValTy::I32, l(buf), i32c(1)));
                    b.assign(total, Expr::Bin(BinOp::Add, ValTy::I32, l(len), i32c(1)));
                },
                |b| {
                    let low = b.bin32(BinOp::And, l(count), i32c(0x7f));
                    let low = b.bin32(BinOp::Or, l(low), i32c(0x80));
                    let high = b.bin32(BinOp::ShrU, l(count), i32c(7));
                    b.store(MemTy::U8, l(buf), 0, l(low));
                    b.store(MemTy::U8, l(buf), 1, l(high));
                    b.assign(total, Expr::Bin(BinOp::Add, ValTy::I32, l(len), i32c(2)));
                },
            );
            let r = Self::answer_area(m, self.types.size(&draw_ret).max(4));
            let args = vec![l(ptr), l(total), r];
            // A refusal is the engine's to report; the shapes are checked for it
            // before they go in (finite, at most the frame's budget).
            if self.checked_read(&draw_sig, &args, b).is_ok() {
                b.emit(Inst::Call {
                    callee: draw.clone(),
                    args,
                    results: vec![],
                });
            }
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`SYNCED_FN`]: the `sync` events this machine heard this frame
    /// (`HostEvent::SyncedEvent`, the host's bit `bit`: the entity by this machine's
    /// handle, the event's key, its values' bytes), each run by the client handlers
    /// of its key on that entity, if it carries their components. The values are
    /// read as a raise wrote them. A handler that faults is said in this machine's
    /// log and leaves its vars as they were; one that ends writes back what it
    /// changed. Every mod's synced events reach this system: the key says whose
    /// (E3 would hand a mod its own) [C9].
    pub(crate) fn synced_system(
        &self,
        m: &mut Module,
        runs: &[SyncRun<'_>],
        frames: &[Frame<'_>],
        variant: u32,
    ) -> Result<Function, String> {
        let st = self.client_state(m);
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let keys: Vec<(Operand, i32)> = runs
            .iter()
            .map(|r| {
                (
                    Operand::Data(m.data(r.key.as_bytes().to_vec())),
                    r.key.len() as i32,
                )
            })
            .collect();
        let mut b = FnBuilder::new(SYNCED_FN, vec![ValTy::I32], vec![]);
        let bundle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        let te = Self::answer_area(m, 8);
        let args = vec![te.clone()];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, te.clone(), 0);
        let len = b.load(MemTy::I32, te, 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = patina_link::codec::read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            // `HostEventRecord { tick, event }`: only synced events come here.
            let _tick = patina_link::codec::read_varint(b, p);
            let which = patina_link::codec::read_varint32(b, p);
            let other = b.bin32(BinOp::Ne, l(which), i32c(variant as i32));
            b.if_(l(other), |b| b.ret(vec![]));
            let entity = patina_link::codec::read_varint(b, p);
            let klen = patina_link::codec::read_varint32(b, p);
            let kat = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(klen)));
            let alen = patina_link::codec::read_varint32(b, p);
            let aat = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(alen)));
            for (run, (data, n)) in runs.iter().zip(&keys) {
                let same = b.call_fn(
                    patina_ir::runtime::STR_EQ,
                    vec![l(kat), l(klen), data.clone(), i32c(*n)],
                    &[ValTy::I32],
                )[0];
                let fr = &frames[run.component];
                let touch = crate::frames::Touch::client(frames, &run.reach, run.access);
                let has_vars = touch.writes[run.component] != 0;
                if has_vars {
                    match self.client_flush_fn(m, frames, run.component) {
                        Ok(f) => crate::glue::add_once(m, f),
                        Err(e) => failure = Err(e),
                    }
                }
                b.if_(l(same), |b| {
                    b.block_(|b| {
                        // The client component, and what it needs as this machine
                        // has it, are on the entity.
                        let mut parts = vec![fr.parts[0].key(self.key_ns)];
                        for &c in run.reach.iter().skip(1) {
                            if let Some(p) = frames[c].parts.iter().find(|p| {
                                !p.settings && p.audience == patina_sema::Audience::Public
                            }) {
                                parts.push(p.key(self.key_ns));
                            }
                        }
                        for key in parts {
                            match self.read_type(
                                b,
                                m,
                                l(bundle),
                                l(entity),
                                crate::decls::type_id(&key),
                            ) {
                                Ok((has, _, _)) => {
                                    let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
                                    b.emit(Inst::BrIf(l(absent), 0));
                                }
                                Err(e) => failure = Err(e),
                            }
                        }
                        let ctx = self.open_frames_touching(
                            b,
                            frames,
                            &run.reach,
                            &touch,
                            l(bundle),
                            l(entity),
                        );
                        b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
                        let mut args = vec![l(ctx), l(entity), l(entity)];
                        let q = b.set(ValTy::I32, Expr::Op(l(aat)));
                        for param in &run.handler.params {
                            let outs: Vec<patina_ir::Local> = patina_ir::lower::flat(param.ty)
                                .into_iter()
                                .map(|t| b.local(t))
                                .collect();
                            patina_link::wire::decode(b, param.ty, &outs, &mut 0, q);
                            args.extend(outs.into_iter().map(l));
                        }
                        b.call_fn(&run.handler.qualified, args, &[]);
                        let faulted = b.set(ValTy::I32, g(st.faulted));
                        let ended = b.un(UnOp::Eqz, ValTy::I32, l(faulted));
                        if has_vars {
                            b.if_(l(ended), |b| {
                                b.call_fn(
                                    &crate::frames::client_flush_name(run.component),
                                    vec![l(ctx)],
                                    &[],
                                );
                            });
                        }
                    });
                });
            }
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`INPUT_FN`]: each client handler of a press or release, on this machine's
    /// player's body when it carries the handler's component (and what it needs),
    /// when this input tick's action states have the action's edge
    /// ([`INPUT_STATE`]). The handler runs with the body's frames opened and its
    /// client vars written back, as a `sync` event's does [P1, P6; client-team, E2].
    pub(crate) fn input_system(
        &self,
        m: &mut Module,
        runs: &[PressRun<'_>],
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let st = self.client_state(m);
        let me = self.local_player()?;
        let keys: Vec<(Operand, i32)> = runs
            .iter()
            .map(|r| {
                (
                    Operand::Data(m.data(r.key.as_bytes().to_vec())),
                    r.key.len() as i32,
                )
            })
            .collect();
        let mut b = FnBuilder::new(INPUT_FN, vec![ValTy::I32], vec![]);
        let bundle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        let (has, p, _) = self.resource_bytes(&mut b, m, me)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![]));
        let body = patina_link::codec::read_varint(&mut b, p);
        let mut failure: Result<(), String> = Ok(());
        for (run, (data, n)) in runs.iter().zip(&keys) {
            let fr = &frames[run.component];
            let has_vars = fr
                .parts
                .iter()
                .any(|p| crate::decls::client_vars_part(fr.component, p));
            if has_vars {
                match self.client_flush_fn(m, frames, run.component) {
                    Ok(f) => crate::glue::add_once(m, f),
                    Err(e) => failure = Err(e),
                }
            }
            let which = i32c(if run.release { 2 } else { 1 });
            let edge = b.call_fn(
                INPUT_STATE,
                vec![l(body), data.clone(), i32c(*n), which],
                &[ValTy::I32],
            )[0];
            b.if_(l(edge), |b| {
                b.block_(|b| {
                    // The client component, and what it needs as this machine has
                    // it, are on the body.
                    let mut parts = vec![fr.parts[0].key(self.key_ns)];
                    for &c in run.reach.iter().skip(1) {
                        if let Some(p) = frames[c]
                            .parts
                            .iter()
                            .find(|p| !p.settings && p.audience == patina_sema::Audience::Public)
                        {
                            parts.push(p.key(self.key_ns));
                        }
                    }
                    for key in parts {
                        match self.read_type(b, m, l(bundle), l(body), crate::decls::type_id(&key))
                        {
                            Ok((has, _, _)) => {
                                let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
                                b.emit(Inst::BrIf(l(absent), 0));
                            }
                            Err(e) => failure = Err(e),
                        }
                    }
                    let touch = crate::frames::Touch::client(frames, &run.reach, run.access);
                    let ctx = self.open_frames_touching(
                        b,
                        frames,
                        &run.reach,
                        &touch,
                        l(bundle),
                        l(body),
                    );
                    b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
                    b.call_fn(&run.handler.qualified, vec![l(ctx), l(body), l(body)], &[]);
                    let faulted = b.set(ValTy::I32, g(st.faulted));
                    let ended = b.un(UnOp::Eqz, ValTy::I32, l(faulted));
                    if has_vars {
                        b.if_(l(ended), |b| {
                            b.call_fn(
                                &crate::frames::client_flush_name(run.component),
                                vec![l(ctx)],
                                &[],
                            );
                        });
                    }
                });
            });
        }
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// This frame's `dt` from the frame clock: its first four bytes, an `f32`.
    fn read_dt(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        bundle: Operand,
        st: ClientState,
    ) -> Result<(), String> {
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        let args = vec![bundle, i64c(self.frame_clock()? as i64), r.clone()];
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        b.emit(Inst::SetGlobal(st.dt, i32c(0)));
        let has = b.load(MemTy::U8, r.clone(), 0);
        b.if_(l(has), |b| {
            let ptr = b.load(MemTy::I32, r.clone(), po);
            let len = b.load(MemTy::I32, r.clone(), po + 4);
            let enough = b.bin32(BinOp::GeU, l(len), i32c(4));
            b.if_(l(enough), |b| {
                let bits = b.load(MemTy::I32, l(ptr), 0);
                b.emit(Inst::SetGlobal(st.dt, l(bits)));
            });
        });
        Ok(())
    }
}

/// How a shared function's copy for client code is named: `Lane.covers` is
/// `Lane.covers@client`.
pub const CLIENT_COPY: &str = "@client";

/// Client code's faults return instead of trapping (answer 11): in each function of
/// a client component (named `<Component>.…`), a fault (the host's fault call, then
/// a trap) reports its problem (E8), marks the run faulted and returns; a call to another of client code's functions returns at
/// once when the callee faulted. Run after the host instructions are lowered.
///
/// A function client code shares with the server (a struct's or an extended
/// type's that only computes, `crate::dialect::client::computes`) traps for the
/// server and must return for a frame. So each one of the mod's source that
/// client code reaches and that can fault, itself or through what it calls, is
/// copied for client code ([`CLIENT_COPY`]): the copy's faults return as a client
/// function's do, client code calls the copy, and the server's is left as it was.
/// One that cannot fault is called as it is.
pub(crate) fn client_faults(m: &mut Module, st: ClientState, client: &[String]) -> bool {
    let is_client = |name: &str| {
        name.split_once('.')
            .is_some_and(|(c, _)| client.iter().any(|x| x == c))
    };
    let copied = shared_copies(m, &is_client);
    let is_client = |name: &str| is_client(name) || name.ends_with(CLIENT_COPY);
    let mut names: Vec<String> = m
        .functions
        .iter()
        .filter(|f| is_client(&f.name))
        .map(|f| f.name.clone())
        .collect();
    // `me` before this machine's body spawns marks the run faulted.
    names.push(ME.to_string());
    // So does the place of an entity this machine doesn't draw [D2], and a
    // carrier or another entity's part this machine doesn't hold [D3].
    names.push(DRAWN.to_string());
    names.push(CARRIER.to_string());
    names.extend(
        m.functions
            .iter()
            .filter(|f| f.name.starts_with(patina_ir::REMOTE_PART))
            .map(|f| f.name.clone()),
    );
    // So do `camera` and `pointer` before this machine has one, and the device
    // before its first refresh [tier 1].
    names.extend(CAMERA_FNS.map(String::from));
    names.extend(POINTER_FNS.map(String::from));
    names.extend(DEVICE_FNS.map(String::from));
    // And a client call the engine refused, which says so [tier 1].
    names.extend(REFUSING_FNS.map(String::from));
    // And a ray, which reads the camera or the pointer [tier 1].
    names.extend(RAY_FNS.map(String::from));
    // And a read of a `sync(owner)` var on a machine that isn't its owner's.
    names.extend(
        m.functions
            .iter()
            .filter(|f| f.name.starts_with(patina_ir::OWNERS_PART))
            .map(|f| f.name.clone()),
    );
    let mut faults = false;
    for f in &mut m.functions {
        if !is_client(&f.name) {
            continue;
        }
        let results = f.results.clone();
        let mut body = std::mem::take(&mut f.body);
        if !copied.is_empty() {
            call_copies(&mut body, &copied);
        }
        f.body = rewrite_faults(body, st, &results, &names, &mut faults);
    }
    faults
}

/// Copy, for client code, each function of the mod's source that client code
/// reaches outside its own components and that can fault ([`client_faults`]).
/// Gives the names copied; each copy is the function as it stands, named with
/// [`CLIENT_COPY`], its calls not yet turned to the copies.
fn shared_copies(m: &mut Module, is_client: &dyn Fn(&str) -> bool) -> Vec<String> {
    // What a function calls, of the mod's source outside client code. Generated
    // code (no declaration) is the same for every caller, as it was.
    let shared = |m: &Module, name: &str| {
        !is_client(name) && m.function(name).is_some_and(|f| f.decl.is_some())
    };
    let called = |m: &Module, body: &[Inst]| {
        let mut out: Vec<String> = Vec::new();
        patina_link::scan::each_inst(body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && shared(m, name)
                && !out.contains(name)
            {
                out.push(name.clone());
            }
        });
        out
    };
    // Everything client code reaches, through the calls between them.
    let mut reached: Vec<String> = Vec::new();
    let mut next: Vec<String> = m
        .functions
        .iter()
        .filter(|f| is_client(&f.name))
        .flat_map(|f| called(m, &f.body))
        .collect();
    while let Some(name) = next.pop() {
        if reached.contains(&name) {
            continue;
        }
        if let Some(f) = m.function(&name) {
            next.extend(called(m, &f.body));
        }
        reached.push(name);
    }
    if reached.is_empty() {
        return reached;
    }
    // Of those, the ones that can fault: a fault of their own, or a call of one
    // that can.
    let faults = |body: &[Inst]| patina_link::scan::calls(body, crate::glue::FAULT);
    let mut copied: Vec<String> = Vec::new();
    loop {
        let more: Vec<String> = reached
            .iter()
            .filter(|name| !copied.contains(name))
            .filter(|name| {
                m.function(name).is_some_and(|f| {
                    faults(&f.body) || called(m, &f.body).iter().any(|c| copied.contains(c))
                })
            })
            .cloned()
            .collect();
        if more.is_empty() {
            break;
        }
        copied.extend(more);
    }
    // In the module's order, so a build is the same build each time.
    let copies: Vec<Function> = m
        .functions
        .iter()
        .filter(|f| copied.contains(&f.name))
        .map(|f| {
            let mut copy = f.clone();
            copy.name = format!("{}{CLIENT_COPY}", f.name);
            copy
        })
        .collect();
    m.functions.extend(copies);
    copied
}

/// Turn each call of a function in `copied` to its copy for client code.
fn call_copies(body: &mut [Inst], copied: &[String]) {
    for i in body {
        match i {
            Inst::Call {
                callee: Callee::Func(name),
                ..
            } if copied.contains(name) => name.push_str(CLIENT_COPY),
            Inst::Block(b) | Inst::Loop(b) => call_copies(b, copied),
            Inst::If {
                then, otherwise, ..
            } => {
                call_copies(then, copied);
                call_copies(otherwise, copied);
            }
            _ => {}
        }
    }
}

fn rewrite_faults(
    body: Vec<Inst>,
    st: ClientState,
    results: &[ValTy],
    names: &[String],
    faults: &mut bool,
) -> Vec<Inst> {
    let mut out = Vec::with_capacity(body.len());
    let mut it = body.into_iter().peekable();
    while let Some(i) = it.next() {
        match i {
            Inst::Call {
                callee: Callee::Func(name),
                args,
                ..
            } if name == crate::glue::FAULT && matches!(it.peek(), Some(Inst::Trap)) => {
                it.next();
                *faults = true;
                // Its problem, with its line and the entity, in this machine's
                // script log; the run goes on (E8).
                out.push(Inst::Call {
                    callee: Callee::Func(crate::glue::REPORT.into()),
                    args,
                    results: vec![],
                });
                out.push(Inst::SetGlobal(st.faulted, i32c(1)));
                out.push(Inst::Return(zeros(results)));
            }
            Inst::Call {
                callee: Callee::Func(name),
                args,
                results: r,
            } if names.contains(&name) => {
                out.push(Inst::Call {
                    callee: Callee::Func(name),
                    args,
                    results: r,
                });
                out.push(Inst::If {
                    cond: Operand::Global(st.faulted),
                    then: vec![Inst::Return(zeros(results))],
                    otherwise: vec![],
                });
            }
            Inst::Block(b) => out.push(Inst::Block(rewrite_faults(b, st, results, names, faults))),
            Inst::Loop(b) => out.push(Inst::Loop(rewrite_faults(b, st, results, names, faults))),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: rewrite_faults(then, st, results, names, faults),
                otherwise: rewrite_faults(otherwise, st, results, names, faults),
            }),
            other => out.push(other),
        }
    }
    out
}

fn zeros(results: &[ValTy]) -> Vec<Operand> {
    results
        .iter()
        .map(|t| match t {
            ValTy::I32 => i32c(0),
            ValTy::I64 => i64c(0),
            ValTy::F64 => Operand::F64(0),
            ValTy::F32 => Operand::F32(0),
        })
        .collect()
}

/// When only client code faulted, nothing calls the trapping fault any more: it and
/// the host's `failing` go, so a mod pays only for what it uses.
pub(crate) fn drop_unused_fault(m: &mut Module) {
    if m.functions
        .iter()
        .any(|f| patina_link::scan::calls(&f.body, crate::glue::FAULT))
    {
        return;
    }
    let Some(at) = m
        .functions
        .iter()
        .position(|f| f.name == crate::glue::FAULT)
    else {
        return;
    };
    m.functions.remove(at);
    let mut called = false;
    for f in &m.functions {
        patina_link::scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Import { name, .. },
                ..
            } = i
                && name == "failing"
            {
                called = true;
            }
        });
    }
    if !called {
        m.imports.retain(|i| i.name != "failing");
    }
}

/// `v` (an `i64`) as LEB128 at `here`, which ends past it.
pub(crate) fn leb_u64(b: &mut FnBuilder, here: patina_ir::Local, v: patina_ir::Local) {
    let v = b.set(ValTy::I64, Expr::Op(l(v)));
    b.loop_(|b| {
        let low = b.set(
            ValTy::I64,
            Expr::Bin(BinOp::And, ValTy::I64, l(v), Operand::I64(0x7f)),
        );
        b.assign(v, Expr::Bin(BinOp::ShrU, ValTy::I64, l(v), Operand::I64(7)));
        let more = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I64, l(v), Operand::I64(0)),
        );
        let low = b.un(UnOp::Wrap, ValTy::I64, l(low));
        let flag = b.bin32(BinOp::Shl, l(more), i32c(7));
        let byte = b.bin32(BinOp::Or, l(low), l(flag));
        b.store(MemTy::U8, l(here), 0, l(byte));
        b.assign(here, Expr::Bin(BinOp::Add, ValTy::I32, l(here), i32c(1)));
        b.emit(Inst::BrIf(l(more), 0));
    });
}

// ---- Input contexts and rumble [tier 1] ------------------------------------------------

/// [`REPORT_REFUSED`].
pub(crate) fn report_refused_fn() -> Function {
    let mut params = vec![ValTy::I32; 9];
    params.push(ValTy::I64);
    let mut b = FnBuilder::new(REPORT_REFUSED, params, vec![]);
    let texts: Vec<(patina_ir::Local, patina_ir::Local)> = (0..4)
        .map(|k| (b.param(2 * k), b.param(2 * k + 1)))
        .collect();
    let total = b.set(ValTy::I32, Expr::Op(i32c(0)));
    for (_, n) in &texts {
        b.assign(total, Expr::Bin(BinOp::Add, ValTy::I32, l(total), l(*n)));
    }
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(total), i32c(1)],
        &[ValTy::I32],
    )[0];
    let at = b.set(ValTy::I32, Expr::Op(l(buf)));
    for (p, n) in &texts {
        b.emit(Inst::Copy {
            dst: l(at),
            src: l(*p),
            len: l(*n),
        });
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), l(*n)));
    }
    let (site, subject) = (b.param(8), b.param(9));
    b.call_fn(
        crate::glue::REPORT,
        vec![l(buf), l(total), l(site), l(subject)],
        &[],
    );
    b.ret(vec![]);
    b.finish()
}

/// Hold `v` to `lo..=hi`.
/// `atan2(y, x)` in radians, worked out by the compiled code to the last bit of an
/// `f64` or so: Cephes' `atan` over the smaller of the two over the larger (above 0.66
/// reduced by `pi/4`), then put in its quarter. 0 when both are 0. Client code only:
/// a camera's angles, nothing in the tick [tier 1; compiler-fixes].
pub(crate) fn atan2_f64(b: &mut FnBuilder, y: Operand, x: Operand) -> patina_ir::Local {
    const P: [f64; 5] = [
        -0.875_060_860_003_190_4,
        -16.157_537_187_333_652,
        -75.008_557_923_147_05,
        -122.886_668_449_013_61,
        -64.850_219_049_420_25,
    ];
    const Q: [f64; 5] = [
        24.858_464_901_423_062,
        165.027_009_831_698_85,
        432.881_060_491_290_27,
        485.390_399_635_913_7,
        194.550_657_148_261_4,
    ];
    let f = |v: f64| Operand::F64(v.to_bits());
    let bin = |b: &mut FnBuilder, op: BinOp, a: Operand, c: Operand| {
        b.set(ValTy::F64, Expr::Bin(op, ValTy::F64, a, c))
    };
    let cmp = |b: &mut FnBuilder, op: BinOp, a: Operand, c: Operand| {
        b.set(ValTy::I32, Expr::Bin(op, ValTy::F64, a, c))
    };
    let ax = b.un(UnOp::FAbs, ValTy::F64, x.clone());
    let ay = b.un(UnOp::FAbs, ValTy::F64, y.clone());
    let steep = cmp(b, BinOp::GtS, l(ay), l(ax));
    let hi = b.set(ValTy::F64, Expr::Op(l(ax)));
    let lo = b.set(ValTy::F64, Expr::Op(l(ay)));
    b.if_(l(steep), |b| {
        b.assign(hi, Expr::Op(l(ay)));
        b.assign(lo, Expr::Op(l(ax)));
    });
    let r = b.set(ValTy::F64, Expr::Op(f(0.0)));
    let some = cmp(b, BinOp::GtS, l(hi), f(0.0));
    b.if_(l(some), |b| {
        let a = bin(b, BinOp::DivS, l(lo), l(hi));
        let base = b.set(ValTy::F64, Expr::Op(f(0.0)));
        let big = cmp(b, BinOp::GtS, l(a), f(0.66));
        b.if_(l(big), |b| {
            b.assign(base, Expr::Op(f(std::f64::consts::FRAC_PI_4)));
            let num = bin(b, BinOp::Sub, l(a), f(1.0));
            let den = bin(b, BinOp::Add, l(a), f(1.0));
            b.assign(a, Expr::Bin(BinOp::DivS, ValTy::F64, l(num), l(den)));
        });
        let z = bin(b, BinOp::Mul, l(a), l(a));
        let p = b.set(ValTy::F64, Expr::Op(f(P[0])));
        for c in &P[1..] {
            let t = bin(b, BinOp::Mul, l(p), l(z));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::F64, l(t), f(*c)));
        }
        let q = bin(b, BinOp::Add, l(z), f(Q[0]));
        for c in &Q[1..] {
            let t = bin(b, BinOp::Mul, l(q), l(z));
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::F64, l(t), f(*c)));
        }
        let zp = bin(b, BinOp::Mul, l(z), l(p));
        let ratio = bin(b, BinOp::DivS, l(zp), l(q));
        let ar = bin(b, BinOp::Mul, l(a), l(ratio));
        let s = bin(b, BinOp::Add, l(ar), l(a));
        b.assign(r, Expr::Bin(BinOp::Add, ValTy::F64, l(base), l(s)));
    });
    b.if_(l(steep), |b| {
        b.assign(
            r,
            Expr::Bin(BinOp::Sub, ValTy::F64, f(std::f64::consts::FRAC_PI_2), l(r)),
        )
    });
    let left = cmp(b, BinOp::LtS, x, f(0.0));
    b.if_(l(left), |b| {
        b.assign(
            r,
            Expr::Bin(BinOp::Sub, ValTy::F64, f(std::f64::consts::PI), l(r)),
        )
    });
    let down = cmp(b, BinOp::LtS, y, f(0.0));
    b.if_(l(down), |b| {
        b.assign(r, Expr::Bin(BinOp::Sub, ValTy::F64, f(0.0), l(r)))
    });
    r
}

pub(crate) fn held_f64(b: &mut FnBuilder, v: Operand, lo: f64, hi: f64) -> patina_ir::Local {
    let x = b.set(ValTy::F64, Expr::Op(v));
    let low = b.set(
        ValTy::I32,
        Expr::Bin(BinOp::LtS, ValTy::F64, l(x), Operand::F64(lo.to_bits())),
    );
    b.if_(l(low), |b| {
        b.assign(x, Expr::Op(Operand::F64(lo.to_bits())))
    });
    let high = b.set(
        ValTy::I32,
        Expr::Bin(BinOp::GtS, ValTy::F64, l(x), Operand::F64(hi.to_bits())),
    );
    b.if_(l(high), |b| {
        b.assign(x, Expr::Op(Operand::F64(hi.to_bits())))
    });
    x
}

impl Glue<'_> {
    /// Whether the engine's `host.json` says it has `feature`.
    pub(crate) fn has_feature(&self, feature: &str) -> bool {
        self.bundle
            .description
            .features
            .get(feature)
            .copied()
            .unwrap_or(false)
    }

    /// After a client call whose answer (`ret`, at `rp`) may be a refusal: on one,
    /// [`REPORT_REFUSED`] says `what`, the `key` when there is one (its address and
    /// length), `then`, how the engine refused it (`the engine refused it (<case>)`
    /// and our words for the case, from `words`; the engine's own words after them
    /// for a case that carries text), with the call's line and entity (`site`,
    /// `subject`); the run is marked faulted and the function returns, so the
    /// calling client code does too [tier 1].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn report_unless_ok(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &wit_parser::Type,
        rp: patina_ir::Local,
        (what, key, then): (&str, Option<(Operand, Operand)>, &str),
        words: &[(&str, &str)],
        (site, subject): (Operand, Operand),
    ) -> Result<(), String> {
        let st = self.client_state(m);
        let (po, _, err) = self.types.result_payload(ret)?;
        let err = err.ok_or("a refusal with no error type")?;
        let cases = self.types.cases(&err)?;
        let words_at = po + self.types.variant_payload(&err).unwrap_or(4);
        let (wp, wl) = Self::text(m, what);
        let (kp, kl) = key.unwrap_or((i32c(0), i32c(0)));
        let mut said: Vec<(Operand, Operand, bool)> = Vec::new();
        for (name, carries) in &cases {
            let ours = words
                .iter()
                .find(|(c, _)| c == name)
                .map(|(_, w)| format!(": {w}"))
                .unwrap_or_default();
            let texted = carries.as_ref().is_some_and(|t| self.types.is_string(t));
            let sep = if texted { ": " } else { "" };
            let (p, n) = Self::text(
                m,
                &format!("{then}the engine refused it ({name}){ours}{sep}"),
            );
            said.push((p, n, texted));
        }
        let (dp, dn) = Self::text(m, &format!("{then}the engine refused it"));
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            let hp = b.set(ValTy::I32, Expr::Op(dp));
            let hn = b.set(ValTy::I32, Expr::Op(dn));
            let xp = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let xn = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for (i, (p, n, texted)) in said.iter().enumerate() {
                let is = b.bin32(BinOp::Eq, l(case), i32c(i as i32));
                b.if_(l(is), |b| {
                    b.assign(hp, Expr::Op(p.clone()));
                    b.assign(hn, Expr::Op(n.clone()));
                    if *texted {
                        let p = b.load(MemTy::I32, l(rp), words_at);
                        let n = b.load(MemTy::I32, l(rp), words_at + 4);
                        b.assign(xp, Expr::Op(l(p)));
                        b.assign(xn, Expr::Op(l(n)));
                    }
                });
            }
            b.call_fn(
                REPORT_REFUSED,
                vec![wp, wl, kp, kl, l(hp), l(hn), l(xp), l(xn), site, subject],
                &[],
            );
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![]);
        });
        Ok(())
    }

    /// An input context function ([`INPUT_CONTEXT_FNS`]): `input.push-context`,
    /// `pop-context` or `context-active` of the context's key. A refused push is
    /// reported with its line and ends the run ([`Self::report_unless_ok`]): no mod
    /// declares the context (`unknown-context`), it is another mod's (`not-owner`) or
    /// a base context (`wrong-band`). An engine without them (`input_contexts`)
    /// builds no mod that switches one [tier 1].
    pub(crate) fn input_context_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        if !self.has_feature("input_contexts") {
            return Err(
                "this engine gives client code no input contexts (`input_contexts`): `me.input.enter`, `leave` and `in` aren't built against it"
                    .into(),
            );
        }
        let member = match name {
            INPUT_ENTER => "push_context",
            INPUT_LEAVE => "pop_context",
            INPUT_ACTIVE => "context_active",
            other => return Err(format!("`{other}` is no input context function")),
        };
        let (iface, func) = self.host_fn("Input", member)?;
        let (call, sig) = self.import(m, &iface, &func)?;
        match name {
            INPUT_ENTER => {
                let ret = self.types.result_of(&iface, &func)?;
                let mut b = FnBuilder::new(
                    name,
                    vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
                    vec![],
                );
                let (key, len) = (b.param(0), b.param(1));
                let (site, subject) = (b.param(2), b.param(3));
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(key), l(len), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: call,
                    args,
                    results: vec![],
                });
                self.report_unless_ok(
                    &mut b,
                    m,
                    &ret,
                    rp,
                    (
                        "the input context `",
                        Some((l(key), l(len))),
                        "` wasn't entered: ",
                    ),
                    &[
                        (
                            "unknown-context",
                            "no mod declares it (`data/declarations/contexts.ron`)",
                        ),
                        (
                            "not-owner",
                            "it is another mod's, and a mod enters only its own",
                        ),
                        (
                            "wrong-band",
                            "it is a base context, which only the game's data sets",
                        ),
                        ("wrong-side", "it was asked on the server"),
                        (
                            "outside-system",
                            "it was asked outside one of the mod's client systems",
                        ),
                    ],
                    (l(site), l(subject)),
                )?;
                b.ret(vec![]);
                Ok(b.finish())
            }
            INPUT_LEAVE => {
                let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![]);
                let args = vec![l(b.param(0)), l(b.param(1))];
                self.checked(&sig, &args, &b)?;
                b.call(call, args, &[]);
                b.ret(vec![]);
                Ok(b.finish())
            }
            _ => {
                let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
                let args = vec![l(b.param(0)), l(b.param(1))];
                self.checked(&sig, &args, &b)?;
                let on = b.call(call, args, &[ValTy::I32]);
                b.ret(vec![l(on[0])]);
                Ok(b.finish())
            }
        }
    }

    /// [`RUMBLE`]: `input.play-haptic` of a `rumble`, the two motors' strengths held
    /// to 0..1 and the time to what a `u16` of milliseconds carries (0 to 65.535 s);
    /// none at or under zero. Its answer (false on every host today: no machine
    /// rumbles yet) is not read. An engine without it (`rumble`) builds no mod that
    /// rumbles [tier 1].
    pub(crate) fn rumble_fn(&self, m: &mut Module) -> Result<Function, String> {
        if !self.has_feature("rumble") {
            return Err(
                "this engine gives client code no rumble (`rumble`): `me.rumble(…)` isn't built against it"
                    .into(),
            );
        }
        let (iface, func) = self.host_fn("Input", "rumble")?;
        let (play, sig) = self.import(m, &iface, &func)?;
        let ty = self.types.param_of(&iface, &func, "effect")?;
        let flat = self.types.flat(&ty)?;
        if flat != [ValTy::I32, ValTy::F32, ValTy::F32, ValTy::I32] {
            return Err(format!(
                "the engine's haptic effect is {flat:?}, which this compiler does not rumble"
            ));
        }
        let case = self.types.case(&ty, "rumble")? as i32;
        let mut b = FnBuilder::new(RUMBLE, vec![ValTy::F64; 3], vec![]);
        let none = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::LeS, ValTy::F64, l(b.param(2)), Operand::F64(0)),
        );
        b.if_(l(none), |b| b.ret(vec![]));
        let (low, high, secs) = (b.param(0), b.param(1), b.param(2));
        let lo = held_f64(&mut b, l(low), 0.0, 1.0);
        let hi = held_f64(&mut b, l(high), 0.0, 1.0);
        let ms = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::Mul,
                ValTy::F64,
                l(secs),
                Operand::F64(1000f64.to_bits()),
            ),
        );
        let ms = held_f64(&mut b, l(ms), 0.0, 65535.0);
        let lo32 = b.un(UnOp::F64ToF32, ValTy::F64, l(lo));
        let hi32 = b.un(UnOp::F64ToF32, ValTy::F64, l(hi));
        let ms64 = b.un(UnOp::F64ToI64, ValTy::F64, l(ms));
        let ms32 = b.un(UnOp::Wrap, ValTy::I64, l(ms64));
        let args = vec![i32c(case), l(lo32), l(hi32), l(ms32)];
        self.checked(&sig, &args, &b)?;
        b.call(play, args, &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }
}

impl Glue<'_> {
    /// [`NOTIFY`]: `client-ui.notify-bytes` of the text's message (a `text` is the
    /// engine's message already) at the level the prelude's `NoticeLevel` names,
    /// for this machine's player alone: asked of another, the run faults. Its
    /// answer (false when the mod's share of notices is full) is not read
    /// [TIER-2 A3].
    pub(crate) fn notify_fn(&self, m: &mut Module) -> Result<Function, String> {
        let st = self.client_state(m);
        let iface = self.iface("manifold:ui/client-ui");
        let (notify, sig) = self.import(m, &iface, "notify-bytes")?;
        let level = self.types.param_of(&iface, "notify-bytes", "level")?;
        let cases: Vec<i32> = ["info", "warn", "error"]
            .iter()
            .map(|c| self.types.case(&level, c).map(|k| k as i32))
            .collect::<Result<_, _>>()?;
        let mut params = vec![ValTy::I64; 5];
        params.extend([ValTy::I32, ValTy::I32, ValTy::I32]);
        let mut b = FnBuilder::new(NOTIFY, params, vec![]);
        let me = b.call_fn(ME, vec![], &[ValTy::I64; 5]);
        let hi = b.bin64(BinOp::Ne, l(b.param(1)), l(me[1]));
        let lo = b.bin64(BinOp::Ne, l(b.param(2)), l(me[2]));
        let other = b.bin32(BinOp::Or, l(hi), l(lo));
        b.if_(l(other), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![]);
        });
        // The prelude's order, as the engine numbers it.
        let which = b.param(7);
        let engine = b.set(ValTy::I32, Expr::Op(i32c(cases[0])));
        for (k, c) in cases.iter().enumerate() {
            let is = b.bin32(BinOp::Eq, l(which), i32c(k as i32));
            b.if_(l(is), |b| b.assign(engine, Expr::Op(i32c(*c))));
        }
        let args = vec![l(engine), l(b.param(5)), l(b.param(6))];
        self.checked(&sig, &args, &b)?;
        b.call(notify, args, &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }
}

// ---- The camera moved [tier 1] --------------------------------------------------------

/// The camera's modes as the prelude's `CameraMode` has them, in its order, each with
/// the engine's name for it in `CameraModeWire`, and in `camera-mode` when client code
/// can ask for it.
const CAMERA_MODES: [(&str, Option<&str>); 5] = [
    ("FirstPerson", Some("first-person")),
    ("Spectator", Some("spectator")),
    ("TopDown", Some("top-down")),
    ("ThirdPerson", None),
    ("ThirdPersonFront", None),
];

/// The most a blend takes, in milliseconds (the engine's).
pub const MOST_BLEND_MS: f64 = 10_000.0;
/// A field of view's least and most, in degrees (the engine's).
pub const FOV_DEGREES: (f64, f64) = (10.0, 150.0);
/// The spectator's most fly speed, in blocks a second (the engine's).
pub const MOST_FLY_SPEED: f64 = 1_000.0;

impl Glue<'_> {
    /// [`CAMERA_MODE`]: the frame's camera read once, its mode the varint after the
    /// field of view, the aspect (`f32`) and the viewport's two varints, after checking
    /// the view's fields and `CameraModeWire`'s cases are the ones this compiler reads
    /// (the prelude's `CameraMode` is their order). No camera yet: as [`Self::camera_fn`].
    fn camera_mode_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_host::schema::{Prim, Ty as S};
        let st = self.client_state(m);
        let id = self.camera_view()?;
        let r = &self.bundle.description.resources["camera_view"];
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the camera's payload `{}` has no schema", r.payload))?
            .shape;
        let S::Ref(t) = shape else {
            return Err(format!("the camera's payload is {shape:?}, not a record"));
        };
        let fields = self.bundle.schemas.fields(t)?;
        let want = [
            ("aspect", S::Prim(Prim::F32)),
            ("viewport_px", S::Array(Box::new(S::Prim(Prim::U32)), 2)),
            ("mode", S::Ref("CameraModeWire".into())),
        ];
        let same = fields.len() >= 7
            && fields[4..7]
                .iter()
                .zip(&want)
                .all(|(f, (n, ty))| f.name == *n && f.ty == *ty);
        if !same {
            let have: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {:?}", f.name, f.ty))
                .collect();
            return Err(format!(
                "the camera is {have:?}, not its field of view followed by the aspect, the viewport and the mode this compiler reads"
            ));
        }
        let modes = self.bundle.schemas.variants("CameraModeWire")?;
        let named: Vec<(String, u32)> = modes.iter().map(|v| (v.name.clone(), v.index)).collect();
        let ours: Vec<(String, u32)> = CAMERA_MODES
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.to_string(), i as u32))
            .collect();
        if named != ours {
            return Err(format!(
                "the camera's modes are {named:?}, not the five this compiler names (`CameraMode`)"
            ));
        }
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let area = Self::answer_area(m, self.types.size(&opt).max(4));
        let mut b = FnBuilder::new(CAMERA_MODE, vec![], vec![ValTy::I32]);
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), area.clone()];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, area.clone(), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![i32c(0)]);
        });
        // Past the eye, the two directions, the field of view and the aspect.
        let cur = b.load(MemTy::I32, area, po);
        let p = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, l(cur), i32c(24 + 12 + 12 + 4 + 4)),
        );
        let _w = patina_link::codec::read_varint(&mut b, p);
        let _h = patina_link::codec::read_varint(&mut b, p);
        let mode = patina_link::codec::read_varint32(&mut b, p);
        b.ret(vec![l(mode)]);
        Ok(b.finish())
    }

    /// The engine's camera function for `member` of `Camera`, after checking this
    /// engine has `camera_control`: one without builds no mod that moves the camera.
    #[allow(clippy::type_complexity)]
    fn camera_control(
        &self,
        m: &mut Module,
        member: &str,
    ) -> Result<
        (
            Callee,
            patina_wasm::abi::CoreSig,
            wit_parser::Type,
            String,
            String,
        ),
        String,
    > {
        if !self.has_feature("camera_control") {
            return Err(
                "this engine gives client code no way to move the camera (`camera_control`): `camera.set_mode`, `move_to` and `set_fly_speed` aren't built against it"
                    .into(),
            );
        }
        let (iface, func) = self.host_fn("Camera", member)?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        Ok((call, sig, ret, iface, func))
    }

    /// How the camera's refusals are said ([`Self::report_unless_ok`]).
    const CAMERA_WORDS: [(&'static str, &'static str); 5] = [
        (
            "not-controller",
            "another mod's exclusive input context holds the input, and with it the camera",
        ),
        (
            "first-person",
            "the camera follows the body in first person: ask for `.spectator` or `.top_down` first",
        ),
        ("invalid", "a value out of range"),
        ("wrong-side", "it was asked on the server"),
        (
            "outside-system",
            "it was asked outside one of the mod's client systems",
        ),
    ];

    /// A camera control function ([`CAMERA_CONTROL_FNS`]) [tier 1]:
    ///
    /// - [`CAMERA_SET_MODE`]`(mode, site, subject)`: `camera.request-camera-mode` of the
    ///   `CameraMode`'s case by its name; a third-person case, which the engine can't be
    ///   asked for, is reported as a refusal of ours.
    /// - [`CAMERA_MOVE_TO`]`(x, y, z, yaw?, pitch?, fov?, over, site, subject)`:
    ///   `request-camera-pose` with the angles in radians as the engine takes them (yaw
    ///   0 looks along -Z, north, and positive turns left; positive pitch looks up), the
    ///   field of view held to 10..150 degrees, and the blend's seconds held to 0..10
    ///   as milliseconds. An angle not given is the camera's own, worked out from the
    ///   frame's [`CAMERA_FORWARD`] ([`atan2_f64`]); with no camera the run ends there,
    ///   as a read of `camera` does.
    /// - [`CAMERA_FLY_SPEED`]`(speed, site, subject)`: `set-spectator-speed`, the speed
    ///   in metres (blocks) a second held to at most 1,000; one not above 0 is the
    ///   engine's to refuse.
    ///
    /// Each refusal is reported with its line and ends the run ([`Self::report_unless_ok`]).
    pub(crate) fn camera_control_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        let member = match name {
            CAMERA_SET_MODE => "set_mode",
            CAMERA_MOVE_TO => "set_pose",
            CAMERA_FLY_SPEED => "set_fly_speed",
            other => return Err(format!("`{other}` is no camera control function")),
        };
        let (call, sig, ret, iface, func) = self.camera_control(m, member)?;
        let f32_of = |b: &mut FnBuilder, v: Operand| b.un(UnOp::F64ToF32, ValTy::F64, v);
        match name {
            CAMERA_SET_MODE => {
                let ty = self.types.param_of(&iface, &func, "mode")?;
                let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32, ValTy::I64], vec![]);
                let (mode, site, subject) = (b.param(0), b.param(1), b.param(2));
                // The engine's case for each of ours it can be asked for.
                let wire = b.set(ValTy::I32, Expr::Op(i32c(-1)));
                for (i, (_, asked)) in CAMERA_MODES.iter().enumerate() {
                    if let Some(asked) = asked {
                        let k = self.types.case(&ty, asked)? as i32;
                        let is = b.bin32(BinOp::Eq, l(mode), i32c(i as i32));
                        b.if_(l(is), |b| b.assign(wire, Expr::Op(i32c(k))));
                    }
                }
                let st = self.client_state(m);
                let (what, what_len) = Self::text(m, "the camera's mode wasn't set: ");
                let (why, why_len) = Self::text(
                    m,
                    "a third-person mode is the player's to choose; code asks for `.first_person`, `.spectator` or `.top_down`",
                );
                let ours = b.bin32(BinOp::LtS, l(wire), i32c(0));
                b.if_(l(ours), |b| {
                    b.call_fn(
                        REPORT_REFUSED,
                        vec![
                            what,
                            what_len,
                            i32c(0),
                            i32c(0),
                            why,
                            why_len,
                            i32c(0),
                            i32c(0),
                            l(site),
                            l(subject),
                        ],
                        &[],
                    );
                    b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
                    b.ret(vec![]);
                });
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(wire), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: call,
                    args,
                    results: vec![],
                });
                self.report_unless_ok(
                    &mut b,
                    m,
                    &ret,
                    rp,
                    ("the camera's mode wasn't set: ", None, ""),
                    &Self::CAMERA_WORDS,
                    (l(site), l(subject)),
                )?;
                b.ret(vec![]);
                Ok(b.finish())
            }
            CAMERA_MOVE_TO => {
                let ty = self.types.param_of(&iface, &func, "pose")?;
                let flat = self.types.flat(&ty)?;
                let want = [
                    ValTy::F64,
                    ValTy::F64,
                    ValTy::F64,
                    ValTy::F32,
                    ValTy::F32,
                    ValTy::I32,
                    ValTy::F32,
                ];
                if flat != want {
                    return Err(format!(
                        "the engine's camera pose is {flat:?}, which this compiler does not place"
                    ));
                }
                let mut params = vec![ValTy::F64; 3];
                params.extend([
                    ValTy::I32,
                    ValTy::F64,
                    ValTy::I32,
                    ValTy::F64,
                    ValTy::I32,
                    ValTy::F64,
                    ValTy::F64,
                    ValTy::I32,
                    ValTy::I64,
                ]);
                let mut b = FnBuilder::new(name, params, vec![]);
                let p: Vec<patina_ir::Local> = (0..12).map(|k| b.param(k)).collect();
                // An angle not given keeps the camera's own: worked out from where it
                // looks (yaw 0 along -Z, turning left: forward is (-sin yaw, _, -cos yaw)
                // on the level).
                let yaw = b.set(ValTy::F64, Expr::Op(l(p[4])));
                let pitch = b.set(ValTy::F64, Expr::Op(l(p[6])));
                let both = b.bin32(BinOp::And, l(p[3]), l(p[5]));
                let missing = b.un(UnOp::Eqz, ValTy::I32, l(both));
                let st = self.client_state(m);
                b.if_(l(missing), |b| {
                    let f = b.call_fn(CAMERA_FORWARD, vec![], &[ValTy::F64; 3]);
                    b.if_(Operand::Global(st.faulted), |b| b.ret(vec![]));
                    let (fx, fy, fz) = (f[0], f[1], f[2]);
                    let no_yaw = b.un(UnOp::Eqz, ValTy::I32, l(p[3]));
                    b.if_(l(no_yaw), |b| {
                        let west = b.un(UnOp::FNeg, ValTy::F64, l(fx));
                        let north = b.un(UnOp::FNeg, ValTy::F64, l(fz));
                        let a = atan2_f64(b, l(west), l(north));
                        b.assign(yaw, Expr::Op(l(a)));
                    });
                    let no_pitch = b.un(UnOp::Eqz, ValTy::I32, l(p[5]));
                    b.if_(l(no_pitch), |b| {
                        let xx = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(fx), l(fx)));
                        let zz = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(fz), l(fz)));
                        let sum =
                            b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(xx), l(zz)));
                        let level = b.un(UnOp::FSqrt, ValTy::F64, l(sum));
                        let a = atan2_f64(b, l(fy), l(level));
                        b.assign(pitch, Expr::Op(l(a)));
                    });
                });
                let yaw = f32_of(&mut b, l(yaw));
                let pitch = f32_of(&mut b, l(pitch));
                let (lo, hi) = FOV_DEGREES;
                // None keeps the player's: the engine reads no value then, and 0 is
                // passed.
                let fov = b.set(ValTy::F64, Expr::Op(Operand::F64(0)));
                let given = held_f64(&mut b, l(p[8]), lo.to_radians(), hi.to_radians());
                b.if_(l(p[7]), |b| b.assign(fov, Expr::Op(l(given))));
                let fov = f32_of(&mut b, l(fov));
                let ms = b.set(
                    ValTy::F64,
                    Expr::Bin(
                        BinOp::Mul,
                        ValTy::F64,
                        l(p[9]),
                        Operand::F64(1000f64.to_bits()),
                    ),
                );
                let ms = held_f64(&mut b, l(ms), 0.0, MOST_BLEND_MS);
                let ms = b.un(UnOp::F64ToI64, ValTy::F64, l(ms));
                let ms = b.un(UnOp::Wrap, ValTy::I64, l(ms));
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![
                    l(p[0]),
                    l(p[1]),
                    l(p[2]),
                    l(yaw),
                    l(pitch),
                    l(p[7]),
                    l(fov),
                    l(ms),
                    l(rp),
                ];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: call,
                    args,
                    results: vec![],
                });
                self.report_unless_ok(
                    &mut b,
                    m,
                    &ret,
                    rp,
                    ("the camera wasn't moved: ", None, ""),
                    &Self::CAMERA_WORDS,
                    (l(p[10]), l(p[11])),
                )?;
                b.ret(vec![]);
                Ok(b.finish())
            }
            _ => {
                let mut b = FnBuilder::new(name, vec![ValTy::F64, ValTy::I32, ValTy::I64], vec![]);
                let (given, site, subject) = (b.param(0), b.param(1), b.param(2));
                let speed = b.set(ValTy::F64, Expr::Op(l(given)));
                let high = b.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GtS,
                        ValTy::F64,
                        l(speed),
                        Operand::F64(MOST_FLY_SPEED.to_bits()),
                    ),
                );
                b.if_(l(high), |b| {
                    b.assign(speed, Expr::Op(Operand::F64(MOST_FLY_SPEED.to_bits())))
                });
                let s32 = f32_of(&mut b, l(speed));
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(s32), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: call,
                    args,
                    results: vec![],
                });
                self.report_unless_ok(
                    &mut b,
                    m,
                    &ret,
                    rp,
                    ("the camera's fly speed wasn't set: ", None, ""),
                    &Self::CAMERA_WORDS,
                    (l(site), l(subject)),
                )?;
                b.ret(vec![]);
                Ok(b.finish())
            }
        }
    }
}

// ---- A ray from client code [tier 1] --------------------------------------------------

/// The longest ray, in blocks (the engine's `MAX_RAY_DISTANCE`).
pub const MOST_RAY: f64 = 4_096.0;

impl Glue<'_> {
    /// A ray function ([`RAY_FNS`]), after checking this engine has `client_raycast`:
    /// one without builds no mod that casts a ray from client code. Each is the
    /// engine's `world-overlay.raycast` (`Client.trace`), its pickable overlay nodes
    /// not asked for.
    ///
    /// - [`CAMERA_TRACE`]`(dx, dy, dz, within, hits) -> Hit?`: from the camera's eye
    ///   ([`CAMERA_POSITION`]) along the direction made one long, entities included
    ///   unless `hits` is `.blocks`; with `.entities` a block hit is none. The hit's
    ///   point is the eye plus the direction times the distance; its entity the
    ///   engine's session handle, as both of client code's entity values; its normal
    ///   zero and its block none, which client code doesn't read [P5].
    /// - [`POINTER_ENTITY`]`(within) -> Entity?`: along the pointer's ray
    ///   ([`POINTER_ORIGIN`], [`POINTER_DIRECTION`]), entities included: the entity
    ///   when the nearest hit is one.
    ///
    /// `within` is held to 0..4,096 blocks, as the engine holds it. No camera or
    /// pointer yet: the run is marked faulted and gives none, and the calling client
    /// code returns, as for [`Self::camera_fn`]. The engine's answer is a postcard
    /// `RayHit`, its variants and fields checked here against the bundle's.
    pub(crate) fn ray_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        use patina_host::schema::{Payload, Prim, Ty as S};
        if !self.has_feature("client_raycast") {
            return Err(
                "this engine gives client code no ray (`client_raycast`): `camera.trace` and `pointer.entity` aren't built against it"
                    .into(),
            );
        }
        // The variants this compiler reads, in the engine's order.
        let p = S::Prim;
        let arr = |t: Prim| S::Array(Box::new(S::Prim(t)), 3);
        let want: [(&str, Vec<(&str, S)>); 3] = [
            (
                "Block",
                vec![
                    ("pos", arr(Prim::I32)),
                    ("normal", arr(Prim::I8)),
                    ("value", p(Prim::U32)),
                    ("distance", p(Prim::F32)),
                ],
            ),
            (
                "Overlay",
                vec![
                    ("node", p(Prim::U32)),
                    ("normal", arr(Prim::F32)),
                    ("distance", p(Prim::F32)),
                ],
            ),
            (
                "Entity",
                vec![
                    ("entity", p(Prim::U64)),
                    ("id", p(Prim::U64)),
                    ("distance", p(Prim::F32)),
                ],
            ),
        ];
        let have = self.bundle.schemas.variants("RayHit")?;
        let same = have.len() == want.len()
            && have.iter().zip(&want).enumerate().all(|(i, (v, (n, fs)))| {
                v.index as usize == i
                    && v.name == *n
                    && matches!(&v.payload, Payload::Struct(f)
                        if f.len() == fs.len()
                            && f.iter().zip(fs).all(|(a, (n, t))| a.name == *n && a.ty == *t))
            });
        if !same {
            return Err(format!(
                "the engine's ray hit is {have:?}, not the block, overlay and entity this compiler reads"
            ));
        }
        let (iface, func) = self.host_fn("Client", "trace")?;
        let (cast, sig) = self.import(m, &iface, &func)?;
        let options = self.types.param_of(&iface, &func, "options")?;
        if self.types.flat(&options)? != [ValTy::I32, ValTy::I32] {
            return Err(format!(
                "the engine's ray options are {options:?}, not the two flags this compiler sets"
            ));
        }
        let opt = self.types.result_of(&iface, &func)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let st = self.client_state(m);
        let camera = name == CAMERA_TRACE;
        let (params, results) = if camera {
            (
                vec![ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::I32],
                crate::predicted::trace_results(),
            )
        } else {
            (vec![ValTy::F64], vec![ValTy::I32, ValTy::I64, ValTy::I64])
        };
        let none: Vec<Operand> = results
            .iter()
            .map(|t| match t {
                ValTy::F64 => Operand::F64(0),
                ValTy::I64 => i64c(0),
                _ => i32c(0),
            })
            .collect();
        let mut b = FnBuilder::new(name, params, results);
        let faulted = |b: &mut FnBuilder| {
            let f = b.set(ValTy::I32, Expr::Op(Operand::Global(st.faulted)));
            b.if_(l(f), |b| b.ret(none.clone()));
        };
        // Where the ray starts and the way it goes.
        let (origin, dir, within, hits) = if camera {
            let o = b.call_fn(CAMERA_POSITION, vec![], &[ValTy::F64; 3]);
            faulted(&mut b);
            let d: Vec<patina_ir::Local> = (0..3).map(|k| b.param(k)).collect();
            (o, d, b.param(3), Some(b.param(4)))
        } else {
            let o = b.call_fn(POINTER_ORIGIN, vec![], &[ValTy::F64; 3]);
            faulted(&mut b);
            let d = b.call_fn(POINTER_DIRECTION, vec![], &[ValTy::F64; 3]);
            faulted(&mut b);
            (o, d, b.param(0), None)
        };
        // One long: the engine makes it so, and the point is found along it.
        let sq = b.set(ValTy::F64, Expr::Op(Operand::F64(0)));
        for d in &dir {
            let s = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(*d), l(*d)));
            b.assign(sq, Expr::Bin(BinOp::Add, ValTy::F64, l(sq), l(s)));
        }
        let len = b.un(UnOp::FSqrt, ValTy::F64, l(sq));
        // Not above 0 (zero, or not a number): no ray.
        let long = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::F64, l(len), Operand::F64(0)),
        );
        let short = b.un(UnOp::Eqz, ValTy::I32, l(long));
        b.if_(l(short), |b| b.ret(none.clone()));
        let unit: Vec<patina_ir::Local> = dir
            .iter()
            .map(|d| {
                b.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::DivS, ValTy::F64, l(*d), l(len)),
                )
            })
            .collect();
        let max = held_f64(&mut b, l(within), 0.0, MOST_RAY);
        let max = b.un(UnOp::F64ToF32, ValTy::F64, l(max));
        // Entities, unless only blocks are asked for (`Hits.blocks` is 0).
        let entities = match hits {
            Some(h) => b.bin32(BinOp::Ne, l(h), i32c(0)),
            None => b.set(ValTy::I32, Expr::Op(i32c(1))),
        };
        let rp = Self::alloc(&mut b, self.types.size(&opt).max(16), 8);
        let mut args: Vec<Operand> = origin.iter().map(|o| l(*o)).collect();
        for u in &unit {
            let x = b.un(UnOp::F64ToF32, ValTy::F64, l(*u));
            args.push(l(x));
        }
        args.extend([l(max), i32c(0), l(entities), l(rp)]);
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: cast,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| b.ret(none.clone()));
        let at = b.load(MemTy::I32, l(rp), po);
        let cur = b.set(ValTy::I32, Expr::Op(l(at)));
        let case = patina_link::codec::read_varint32(&mut b, cur);
        let dist = b.set(ValTy::F64, Expr::Op(Operand::F64(0)));
        let hit = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let f32_at = |b: &mut FnBuilder, cur: patina_ir::Local| {
            let bits = b.load(MemTy::I32, l(cur), 0);
            b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits))
        };
        // A block: its place's three zigzag varints, its face's three bytes, its value.
        let is_block = b.bin32(BinOp::Eq, l(case), i32c(0));
        b.if_(l(is_block), |b| {
            for _ in 0..3 {
                patina_link::codec::read_varint(b, cur);
            }
            b.assign(cur, Expr::Bin(BinOp::Add, ValTy::I32, l(cur), i32c(3)));
            patina_link::codec::read_varint(b, cur);
            let d = f32_at(b, cur);
            b.assign(dist, Expr::Op(l(d)));
        });
        // An entity: its session handle, its durable id (unread), its distance.
        let is_entity = b.bin32(BinOp::Eq, l(case), i32c(2));
        b.if_(l(is_entity), |b| {
            let h = patina_link::codec::read_varint(b, cur);
            b.assign(hit, Expr::Op(l(h)));
            patina_link::codec::read_varint(b, cur);
            let d = f32_at(b, cur);
            b.assign(dist, Expr::Op(l(d)));
        });
        if !camera {
            let other = b.un(UnOp::Eqz, ValTy::I32, l(is_entity));
            b.if_(l(other), |b| b.ret(none.clone()));
            b.ret(vec![i32c(1), l(hit), l(hit)]);
            return Ok(b.finish());
        }
        // No overlay is asked for: one is no hit. Nor, with `.entities`, a block.
        let either = b.bin32(BinOp::Or, l(is_block), l(is_entity));
        let neither = b.un(UnOp::Eqz, ValTy::I32, l(either));
        b.if_(l(neither), |b| b.ret(none.clone()));
        let only = b.bin32(BinOp::Eq, l(hits.expect("the camera's")), i32c(1));
        let hidden = b.bin32(BinOp::And, l(only), l(is_block));
        b.if_(l(hidden), |b| b.ret(none.clone()));
        let mut out = vec![i32c(1)];
        for (o, u) in origin.iter().zip(&unit) {
            let far = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Mul, ValTy::F64, l(*u), l(dist)),
            );
            let x = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(*o), l(far)));
            out.push(l(x));
        }
        out.extend([l(dist), l(is_entity), l(hit), l(hit)]);
        // No normal and no block: client code's hit is a server hit's point,
        // distance and entity, and reading the others is the server's (tier 1, P5).
        out.extend(none[8..].iter().cloned());
        b.ret(out);
        Ok(b.finish())
    }
}

// ---- What the player would use [tier 1] ------------------------------------------------

/// `me.would_use`: `input.use-target`, `() -> (some, prompt, its length, action, its
/// length, needs a hold, a hold under way, its progress)`, a `Use?` [tier 1].
pub const WOULD_USE: &str = "patina.client.would_use";

impl Glue<'_> {
    /// [`WOULD_USE`]: `input.use-target`, its answer read from the call's area: the
    /// prompt and the action as the engine's texts, whether a hold is needed (its
    /// ticks above 0), and a hold's progress when one is under way. None with nothing
    /// to use. An engine without it (`use_target`) builds no mod that reads it
    /// [tier 1].
    pub(crate) fn would_use_fn(&self, m: &mut Module) -> Result<Function, String> {
        if !self.has_feature("use_target") {
            return Err(
                "this engine tells client code nothing of what the player would use (`use_target`): `me.would_use` isn't built against it"
                    .into(),
            );
        }
        let (iface, func) = self.host_fn("Input", "use_target")?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let opt = self.types.result_of(&iface, &func)?;
        let (po, view) = self.types.option_payload(&opt)?;
        let field = |name: &str| -> Result<(u32, wit_parser::Type), String> {
            let (at, ty) = self.types.field(&view, name)?;
            Ok((po + at, ty))
        };
        let (prompt, pt) = field("prompt")?;
        let (action, at) = field("action")?;
        let (ticks, tt) = field("hold-ticks")?;
        let (hold, ht) = field("hold")?;
        let (hold_at, _) = self.types.option_payload(&ht)?;
        if !self.types.is_string(&pt)
            || !self.types.is_string(&at)
            || self.types.flat(&tt)? != [ValTy::I32]
            || self.types.flat(&ht)? != [ValTy::I32, ValTy::F32]
        {
            return Err(format!(
                "the engine's use view is {view:?}, not the prompt, action, hold ticks and hold this compiler reads"
            ));
        }
        // Whether, the prompt, the action, whether a hold is needed, whether one is
        // under way, and its progress.
        let mut results = vec![ValTy::I32; 7];
        results.push(ValTy::F64);
        let mut b = FnBuilder::new(WOULD_USE, vec![], results);
        let rp = Self::alloc(&mut b, self.types.size(&opt).max(8), 8);
        let args = vec![l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| {
            let mut none = vec![i32c(0); 7];
            none.push(Operand::F64(0));
            b.ret(none);
        });
        let pp = b.load(MemTy::I32, l(rp), prompt);
        let pn = b.load(MemTy::I32, l(rp), prompt + 4);
        let ap = b.load(MemTy::I32, l(rp), action);
        let an = b.load(MemTy::I32, l(rp), action + 4);
        // `hold-ticks`, a `u16`: the low two bytes of the four read.
        let t = b.load(MemTy::I32, l(rp), ticks);
        let t = b.bin32(BinOp::And, l(t), i32c(0xffff));
        let needs = b.bin32(BinOp::Ne, l(t), i32c(0));
        let going = b.load(MemTy::U8, l(rp), hold);
        let bits = b.load(MemTy::I32, l(rp), hold + hold_at);
        let progress = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
        b.ret(vec![
            i32c(1),
            l(pp),
            l(pn),
            l(ap),
            l(an),
            l(needs),
            l(going),
            l(progress),
        ]);
        Ok(b.finish())
    }
}

// ---- The player's device [tier 1] ------------------------------------------------------

/// `me.device`: `manifold:input_device_view`'s `prompt_device`, a `Device` [tier 1].
pub const DEVICE: &str = "patina.client.device";
/// `me.gamepad`: its `family`, a `Gamepad?` (-1 while no pad is connected).
pub const GAMEPAD: &str = "patina.client.gamepad";
/// The device's members: each ends the run, as `camera`'s do, before the view's first
/// refresh.
pub const DEVICE_FNS: [&str; 2] = [DEVICE, GAMEPAD];
/// The frame system's look at the device for `on device_changed(to:)`, once a frame:
/// `() -> (changed, device)`. Not changed on the first frame it is seen, nor while
/// there is no view.
pub const DEVICE_CHANGED: &str = "patina.client.device_changed";
/// The event a client component hears it by.
pub const DEVICE_CHANGED_EVENT: &str = "device_changed";
/// The prelude's `Device` cases (keyboard and mouse, gamepad, touch) and `Gamepad`
/// cases (the engine's `GamepadFamily`, in its order, `other` its `Generic`): a
/// number past them, from a newer engine, reads as the first `Device` and as
/// `Gamepad.other`.
const DEVICES: i32 = 3;
const GAMEPADS: i32 = 9;

impl Glue<'_> {
    /// `manifold:input_device_view`'s type id, after checking `InputDeviceView` starts
    /// with what this compiler reads at fixed offsets: `prompt_device` and `ui_mode`
    /// (a byte each), then `family` (`Option<u8>`: a byte that says whether, then the
    /// family) [tier 1].
    pub(crate) fn input_device_view(&self) -> Result<u64, String> {
        use patina_host::schema::{Prim, Ty as S};
        let r = self.bundle.description.resources.get("input_device").ok_or(
            "this engine tells client code no device (`resources.input_device`): `me.device`, `me.gamepad` and `on device_changed` aren't built against it",
        )?;
        let shape = &self
            .bundle
            .schemas
            .payloads
            .get(&r.payload)
            .ok_or_else(|| format!("the device's payload `{}` has no schema", r.payload))?
            .shape;
        let S::Ref(t) = shape else {
            return Err(format!("the device's payload is {shape:?}, not a record"));
        };
        let fields = self.bundle.schemas.fields(t)?;
        let want = [
            ("prompt_device", S::Prim(Prim::U8)),
            ("ui_mode", S::Prim(Prim::U8)),
            ("family", S::Option(Box::new(S::Prim(Prim::U8)))),
        ];
        let same = fields.len() >= want.len()
            && fields
                .iter()
                .zip(&want)
                .all(|(f, (n, ty))| f.name == *n && f.ty == *ty);
        if !same {
            let have: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {:?}", f.name, f.ty))
                .collect();
            return Err(format!(
                "the device view is {have:?}, not the prompt device, the menu mode and the pad's family this compiler reads"
            ));
        }
        Ok(r.type_id)
    }

    /// The frame's device view read: whether there is one, and where its bytes are.
    fn read_device(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
    ) -> Result<(patina_ir::Local, patina_ir::Local), String> {
        let id = self.input_device_view()?;
        const READ: &str = "[method]resource-bundle-handle.read-resource";
        let iface = self.iface("manifold:ecs/resource-bundle");
        let (read, sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let area = Self::answer_area(m, self.types.size(&opt).max(4));
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let args = vec![l(bundle), i64c(id as i64), area.clone()];
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, area.clone(), 0);
        let cur = b.load(MemTy::I32, area, po);
        Ok((has, cur))
    }

    /// The `Device` at `cur`: its first byte, the first case when past the cases.
    fn device_at(b: &mut FnBuilder, cur: patina_ir::Local) -> patina_ir::Local {
        let d = b.load(MemTy::U8, l(cur), 0);
        let past = b.bin32(BinOp::GeU, l(d), i32c(DEVICES));
        b.if_(l(past), |b| b.assign(d, Expr::Op(i32c(0))));
        d
    }

    /// A device function ([`DEVICE_FNS`]): the frame's device view read once. No view
    /// yet (before the first frame's refresh): the run is marked faulted and gives
    /// the first case or none, and the calling client code returns, as `camera`'s
    /// members do [tier 1].
    pub(crate) fn device_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(name, vec![], vec![ValTy::I32]);
        let (has, cur) = self.read_device(&mut b, m)?;
        let gamepad = name == GAMEPAD;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(vec![i32c(if gamepad { -1 } else { 0 })]);
        });
        if !gamepad {
            let d = Self::device_at(&mut b, cur);
            b.ret(vec![l(d)]);
            return Ok(b.finish());
        }
        // `family`: none, or the pad's family after the byte that says so.
        let some = b.load(MemTy::U8, l(cur), 2);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| b.ret(vec![i32c(-1)]));
        let f = b.load(MemTy::U8, l(cur), 3);
        let past = b.bin32(BinOp::GeU, l(f), i32c(GAMEPADS));
        b.if_(l(past), |b| b.assign(f, Expr::Op(i32c(GAMEPADS - 1))));
        b.ret(vec![l(f)]);
        Ok(b.finish())
    }

    /// [`DEVICE_CHANGED`]: the device this frame against the one the frame before
    /// (a global of its own, -1 before the first look): changed only when both were
    /// seen and differ. No view: unchanged, and nothing kept [tier 1].
    pub(crate) fn device_changed_fn(&self, m: &mut Module) -> Result<Function, String> {
        let last = *self
            .device_seen
            .borrow_mut()
            .get_or_insert_with(|| m.global(-1));
        let mut b = FnBuilder::new(DEVICE_CHANGED, vec![], vec![ValTy::I32, ValTy::I32]);
        let (has, cur) = self.read_device(&mut b, m)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0)]));
        let d = Self::device_at(&mut b, cur);
        let was = b.set(ValTy::I32, Expr::Op(Operand::Global(last)));
        b.emit(Inst::SetGlobal(last, l(d)));
        let differs = b.bin32(BinOp::Ne, l(was), l(d));
        let seen = b.bin32(BinOp::GeS, l(was), i32c(0));
        let changed = b.bin32(BinOp::And, l(differs), l(seen));
        b.ret(vec![l(changed), l(d)]);
        Ok(b.finish())
    }
}
