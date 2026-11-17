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
//! - **A fault in one entity's `on frame`** says its reason in this machine's script
//!   log at its line, ends that entity's run, and drops the shapes it added; the
//!   other entities draw (answer 11). Its code returns instead of trapping
//!   ([`ClientState::faulted`]).
//! - **Shapes** are encoded as the engine's `FrameShape` (postcard), each kind's
//!   encoder only when the mod draws that kind, into one buffer a frame takes from
//!   the call's heap on its first shape. At most [`MOST_SHAPES`] a frame (the
//!   engine's budget): the ones past it are left out, so a crowd draws its first
//!   2,048 rather than none. A shape with a value that is not finite is left out
//!   (the engine would refuse the frame's call whole).
//! - **`entity.socket(@base:hand_r)`** is `model-pose.frame-of` of the key's name
//!   (`hand_r`) in the pose drawn this frame, the root's place when the model has
//!   no such socket, and the origin when the entity is not drawn.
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
/// `patina.client.socket(entity, key, len) -> x y z`.
pub const SOCKET: &str = "patina.client.socket";
/// The most shapes one mod draws in a frame (the engine's `MAX_FRAME_SHAPES`).
pub const MOST_SHAPES: i32 = 2048;
/// Segments of a rope and of a ring.
const ROPE_SEGMENTS: i32 = 16;
const RING_SEGMENTS: i32 = 32;
/// The frame clock, a client resource.
pub const FRAME_CLOCK: &str = "manifold:frame_clock";

/// What the frame system and client code share, in globals.
#[derive(Clone, Copy, Debug)]
pub struct ClientState {
    /// The frame's shape buffer (two bytes kept in front for the count), or 0
    /// before the frame's first shape.
    pub buf: GlobalId,
    /// Bytes of shapes in it, and how many.
    pub len: GlobalId,
    pub count: GlobalId,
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
    pub style: Vec<u8>,
}

impl Glue<'_> {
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
        let at = fields("FramePoint", "At", &[])?;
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
        Ok(Shapes {
            rope,
            line,
            ring,
            at,
            style,
        })
    }

    /// Where the next shape goes, or 0 when the frame has its most: the buffer is
    /// taken on the frame's first shape, with room for the most.
    fn shape_at(&self, b: &mut FnBuilder, st: ClientState, most_bytes: i32) -> patina_ir::Local {
        let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let count = b.set(ValTy::I32, g(st.count));
        let room = b.bin32(BinOp::LtS, l(count), i32c(MOST_SHAPES));
        b.if_(l(room), |b| {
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

    /// The shape of `size` bytes at the buffer's end is in.
    fn shape_in(b: &mut FnBuilder, st: ClientState, size: i32) {
        let len = b.set(ValTy::I32, g(st.len));
        let len = b.bin32(BinOp::Add, l(len), i32c(size));
        b.emit(Inst::SetGlobal(st.len, l(len)));
        let count = b.set(ValTy::I32, g(st.count));
        let count = b.bin32(BinOp::Add, l(count), i32c(1));
        b.emit(Inst::SetGlobal(st.count, l(count)));
    }

    /// Whether every one of `vals` is finite.
    fn finite(b: &mut FnBuilder, vals: &[patina_ir::Local]) -> patina_ir::Local {
        let all = b.set(ValTy::I32, Expr::Op(i32c(1)));
        for v in vals {
            let d = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(*v), l(*v)));
            let ok = b.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::F64, l(d), Operand::F64(0f64.to_bits())),
            );
            b.assign(all, Expr::Bin(BinOp::And, ValTy::I32, l(all), l(ok)));
        }
        all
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

    fn style_at(b: &mut FnBuilder, at: patina_ir::Local, off: u32, style: &[u8]) {
        for (k, byte) in style.iter().enumerate() {
            b.store(MemTy::U8, l(at), off + k as u32, i32c(i32::from(*byte)));
        }
    }

    /// [`ROPE`]: kind, `At(from)`, `At(to)`, sag (`f32`), 16 segments, the style.
    pub(crate) fn rope_fn(&self, m: &mut Module, sh: &Shapes) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(ROPE, vec![ValTy::F64; 7], vec![]);
        let v: Vec<_> = (0..7).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 25 + 4 + 1 + sh.style.len() as i32;
        let ok = Self::finite(&mut b, &v);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, size);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.rope)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                Self::point(b, at, 26, sh.at, &v[3..6]);
                Self::f32_at(b, at, 51, l(v[6]));
                b.store(MemTy::U8, l(at), 55, i32c(ROPE_SEGMENTS));
                Self::style_at(b, at, 56, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`LINE`]: kind, `At(from)`, `At(to)`, the style.
    pub(crate) fn line_fn(&self, m: &mut Module, sh: &Shapes) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(LINE, vec![ValTy::F64; 6], vec![]);
        let v: Vec<_> = (0..6).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 25 + sh.style.len() as i32;
        let ok = Self::finite(&mut b, &v);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, size);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.line)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                Self::point(b, at, 26, sh.at, &v[3..6]);
                Self::style_at(b, at, 51, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`RING`]: kind, `At(centre)`, the normal (`[f32; 3]`), the radius (`f32`),
    /// 32 segments, the style.
    pub(crate) fn ring_fn(&self, m: &mut Module, sh: &Shapes) -> Function {
        let st = self.client_state(m);
        let mut b = FnBuilder::new(RING, vec![ValTy::F64; 7], vec![]);
        let v: Vec<_> = (0..7).map(|i| b.param(i)).collect();
        let size = 1 + 25 + 12 + 4 + 1 + sh.style.len() as i32;
        let ok = Self::finite(&mut b, &v);
        b.if_(l(ok), |b| {
            let at = self.shape_at(b, st, size);
            b.if_(l(at), |b| {
                b.store(MemTy::U8, l(at), 0, i32c(i32::from(sh.ring)));
                Self::point(b, at, 1, sh.at, &v[0..3]);
                for k in 0..3 {
                    Self::f32_at(b, at, 26 + 4 * k as u32, l(v[3 + k]));
                }
                Self::f32_at(b, at, 38, l(v[6]));
                b.store(MemTy::U8, l(at), 42, i32c(RING_SEGMENTS));
                Self::style_at(b, at, 43, &sh.style);
                Self::shape_in(b, st, size);
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`SOCKET`]`(entity, key, len) -> x y z`: where the socket named by the key's
    /// name is in the pose drawn this frame; else the root's place; else the origin.
    pub(crate) fn socket_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:entity/model-pose");
        const FRAME_OF: &str = "frame-of";
        let (call, sig) = self.import(m, &iface, FRAME_OF)?;
        let ret = self.types.result_of(&iface, FRAME_OF)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("`model-pose.frame-of` answers nothing")?;
        // The pose's place: its first field, three `f64`s.
        let (pose_at, _) = self.types.option_payload(&ok)?;
        let kind = self.types.param_of(&iface, FRAME_OF, "kind")?;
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
        let overlay = self.iface("manifold:render/world-overlay");
        let (draw, draw_sig) = self.import(m, &overlay, "draw-frame")?;
        let draw_ret = self.types.result_of(&overlay, "draw-frame")?;

        let mut b = FnBuilder::new(FRAME_FN, vec![ValTy::I32], vec![]);
        let bundle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        b.emit(Inst::SetGlobal(st.buf, i32c(0)));
        b.emit(Inst::SetGlobal(st.len, i32c(0)));
        b.emit(Inst::SetGlobal(st.count, i32c(0)));
        if dt {
            self.read_dt(&mut b, m, l(bundle), st)?;
        }
        let list = Self::answer_area(m, 8);
        for run in runs {
            let fr = &frames[run.component];
            let part = fr.parts[0].key(self.mod_id);
            let args = vec![
                l(bundle),
                i64c(crate::decls::type_id(&part) as i64),
                list.clone(),
            ];
            self.checked_read(&query_sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: query.clone(),
                args,
                results: vec![],
            });
            let at = b.load(MemTy::I32, list.clone(), 0);
            let n = b.load(MemTy::I32, list.clone(), 4);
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
                            crate::decls::type_id(&p.key(self.mod_id)),
                        ) {
                            Ok((has, _, _)) => {
                                let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
                                b.emit(Inst::BrIf(l(absent), 0));
                            }
                            Err(e) => failure = Err(e),
                        }
                    }
                    let touch = crate::frames::Touch::client(frames, &run.reach);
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
                    b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
                    let mut args = vec![l(ctx), l(entity), i64c(0)];
                    if !run.handler.params.is_empty() {
                        let bits = b.set(ValTy::I32, g(st.dt));
                        args.push(l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits))));
                    }
                    b.call_fn(&run.handler.qualified, args, &[]);
                    let faulted = b.set(ValTy::I32, g(st.faulted));
                    b.if_(l(faulted), |b| {
                        b.emit(Inst::SetGlobal(st.len, l(len)));
                        b.emit(Inst::SetGlobal(st.count, l(count)));
                    });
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
        let args = vec![
            bundle,
            i64c(crate::decls::type_id(FRAME_CLOCK) as i64),
            r.clone(),
        ];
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

/// Client code's faults return instead of trapping (answer 11): in each function of
/// a client component (named `<Component>.…`), a fault (the host's fault call, then
/// a trap) says its reason at its site in this machine's script log, marks the run
/// faulted and returns; a call to another of client code's functions returns at
/// once when the callee faulted. Run after the host instructions are lowered.
pub(crate) fn client_faults(m: &mut Module, st: ClientState, client: &[String]) -> bool {
    let is_client = |name: &str| {
        name.split_once('.')
            .is_some_and(|(c, _)| client.iter().any(|x| x == c))
    };
    let names: Vec<String> = m
        .functions
        .iter()
        .filter(|f| is_client(&f.name))
        .map(|f| f.name.clone())
        .collect();
    let mut faults = false;
    for f in &mut m.functions {
        if !is_client(&f.name) {
            continue;
        }
        let results = f.results.clone();
        let body = std::mem::take(&mut f.body);
        f.body = rewrite_faults(body, st, &results, &names, &mut faults);
    }
    faults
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
                // reason, len, site, subject: the reason at the site, as an error.
                let mut said = args;
                said.truncate(3);
                out.push(Inst::Call {
                    callee: Callee::Func(format!("{}2", patina_ir::PRINT)),
                    args: said,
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
