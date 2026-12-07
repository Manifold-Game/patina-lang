//! Brain hooks on Manifold [H1 to H7] (rung 12; engine asks E1 to E3, E5, E10):
//! the functions of a mod's components that its brain files name, which the
//! engine calls through `plugin-calls` with a postcard `HookCallWire` (a task's
//! resume and stop: a `TaskCallWire`, the call and the frames the task last
//! handed back) and which answer a postcard `HookAnswerWire`.
//!
//! - **Declared** (`ScriptDecls.brain_hooks`): each hook by the names brain files
//!   give it (`shininess`, `Magpie.shininess`; a `pub` component's `pub` function
//!   also by its own name, so another mod's brain can name it `mod:name`), its
//!   shape, and its function: for a task, its start, resume and stop. Each
//!   function is declared to the host (`CallDecls.functions`) with the parts it
//!   reads and writes, which the engine stages for the call from the world with
//!   the tick's pending writes over them (E1).
//! - **A score, a condition, a target** run in `read` mode on the agent: its
//!   frames are loaded from the call's bundle, the brain's entity (a candidate, or
//!   the context's target) is handed to a function that takes one, and the answer
//!   is its number (a float, as `f32`), its `bool`, or its target (an entity's
//!   handle, a place, or none; a player is their body, a placed thing its entity).
//!   A setting or a `var` a brain names as a target runs the function the
//!   compiler made for it (`crate::dialect::brain_getters::target_getters`).
//! - **A task** runs in `run` mode. Its start runs to its first wait and answers
//!   `Started`: `Running` with its frames and the tick it wakes at, or how it
//!   ended, its `Outcome` as `Done` or `Failed(code)` (the `Fail` case's number,
//!   the host's fail code, E10). Its frames are the task runtime's paused stack in
//!   the engine's task encoding, after the wake tick: the engine keeps them in the
//!   task's slot and hands them back (E2). A resume before the wake answers the
//!   same and runs nothing. A task hook declares every wait its frames may be at
//!   (`BrainHookDecl.sites`, the ones `fit` accepts): when the mod's code reloads
//!   under a waiting task, the engine keeps it on the new code only when its
//!   frames are at the new code's waits, and otherwise stops it on the old code
//!   first, so its `defer`s run (engine final list D13). A resume or stop whose
//!   frames are not at a wait this code has, keeping what it keeps there
//!   (function, site, layout), still runs nothing: the task fails `other` and the
//!   problem says why. A stop resumes the frames as cancelled, so the `defer`s
//!   run, innermost first, and answers `Stopped`.
//! - **A hook belongs to its component** (`BrainHookDecl.component`, the base
//!   part's type id): the engine links it only for an archetype that has that
//!   component (engine final list D15). An agent that lost the component at run
//!   time still fails the call in words, and that failure counts against that
//!   creature alone (D14).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
};
use patina_sema::brains::{HookMember, SlotShape};
use patina_sema::{HostPrelude, Repr, Ty, UnitSig};

use crate::decls::type_id;
use crate::frames::Touch;
use crate::glue::{Frame, Glue};
use crate::tasks::{FRAME, begin_resume, read_stack, zero_op};
use patina_link::codec::{VARINT_WRITE, read_varint, read_varint32};

/// `state(now, frames, count, cancelled) -> where pushed frames go`: the task
/// runtime's state for a task's call, shared by a mod's task hooks.
const HOOK_STATE: &str = "patina.hook.state";
/// `answer(prefix, status, case, reason) -> (bytes, len)`: a task's answer.
const HOOK_ANSWER: &str = "patina.hook.answer";
/// `fit(frames, count) -> bool`: whether a task's frames are at waits this code has.
const HOOK_FIT: &str = "patina.hook.fit";

/// One hook a mod declares.
pub struct Hook<'a> {
    /// The component's index in the mod.
    pub component: usize,
    pub comp: &'a UnitSig,
    /// The names brain files give it, without the mod.
    pub names: Vec<String>,
    pub shape: SlotShape,
    /// The function it runs: `Magpie.shininess`, or `Magpie.nest` for the one the
    /// compiler made for a setting.
    pub qualified: String,
    /// What it takes: nothing, or the brain's entity.
    pub takes: Option<Ty>,
    pub ret: Ty,
    /// It waits: lowered resumable.
    pub resumable: bool,
    /// The body that is its function, for what it touches.
    pub body: crate::BodyRef,
    /// The brain that names it, as a message says it (`magpie`), and the name it
    /// writes: for the words when an agent lacks the component.
    pub brain: Option<String>,
    /// A world component's function (`world.Seasons.grazing_factor`): the hook is
    /// the function the compiler made that calls it on the world's carrier, which
    /// needs nothing of the creature, so it belongs to no component of it [H2].
    pub world: bool,
}

/// The kind of call an entry answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A score's, a condition's or a target's one function.
    Hook,
    Start,
    Resume,
    Stop,
}

impl Part {
    fn word(self) -> &'static str {
        match self {
            Part::Hook => "hook",
            Part::Start => "start",
            Part::Resume => "resume",
            Part::Stop => "stop",
        }
    }
}

impl Hook<'_> {
    /// The function's name as the engine knows it: `<mod>::Magpie.shininess#hook`.
    pub fn function_name(&self, mod_id: &str, part: Part) -> String {
        format!("{mod_id}::{}#{}", self.qualified, part.word())
    }

    pub fn function_id(&self, mod_id: &str, part: Part) -> u64 {
        type_id(&self.function_name(mod_id, part))
    }

    pub fn entry_name(&self, part: Part) -> String {
        format!("patina.hook.{}#{}", self.qualified, part.word())
    }

    /// The parts of a call it answers.
    pub fn parts(&self) -> &'static [Part] {
        match self.shape {
            SlotShape::Task => &[Part::Start, Part::Resume, Part::Stop],
            _ => &[Part::Hook],
        }
    }
}

/// The shape a function giving `ret` fits, for a `pub` function another mod's
/// brain may name: a number a score, a `bool` a condition, `Outcome` a task, an
/// entity or a place a target.
fn shape_of(prelude: &HostPrelude, ret: Ty) -> Option<SlotShape> {
    match ret {
        Ty::Int | Ty::Float => Some(SlotShape::Score),
        Ty::Bool => Some(SlotShape::Condition),
        t if Some(t) == prelude.host_ty("Outcome") => Some(SlotShape::Task),
        t => {
            let inner = t.inner().unwrap_or(t);
            let target = match inner {
                t if t.is_a_carrier() => true,
                Ty::Host(h) => {
                    matches!(h.repr, Repr::Entity | Repr::Placed) || h.repr.is_layout("point")
                }
                _ => false,
            };
            target.then_some(SlotShape::Target)
        }
    }
}

/// Every hook the mod declares: what its own brain files name, and each `pub`
/// function of a `pub` component that fits a shape, which another mod's brain
/// may name [X4].
pub fn hooks<'a>(
    prelude: &HostPrelude,
    components: &'a [UnitSig],
    public: &dyn Fn(&UnitSig) -> bool,
) -> Vec<Hook<'a>> {
    let mut out: Vec<Hook<'a>> = Vec::new();
    let getters = crate::dialect::brain_getters::target_getters(prelude, components);
    let drop = prelude.host_ty("ItemDrop");
    let mut add = |h: Hook<'a>, names: &[String]| {
        if let Some(had) = out
            .iter_mut()
            .find(|x| x.qualified == h.qualified && x.shape == h.shape)
        {
            for n in names {
                if !had.names.contains(n) {
                    had.names.push(n.clone());
                }
            }
            return;
        }
        let mut h = h;
        h.names = names.to_vec();
        out.push(h);
    };
    for (ci, c) in components.iter().enumerate() {
        for u in &c.hooks {
            let brain = u
                .brain
                .as_deref()
                .map(|b| b.rsplit(':').next().unwrap_or(b).replace('_', " "));
            let hook = match u.member {
                // A world component's function: the function made for it, called
                // on the world's carrier [H2].
                HookMember::Fn(fi) if u.world => {
                    let f = &c.fns[fi];
                    let qualified =
                        crate::dialect::brain_getters::world_hook_name(&c.name, &f.name);
                    let Some(k) = getters.iter().position(|(_, b)| b.qualified == qualified) else {
                        continue;
                    };
                    Hook {
                        component: ci,
                        comp: c,
                        names: Vec::new(),
                        shape: u.shape,
                        qualified,
                        takes: f.params.first().map(|p| p.ty),
                        ret: f.ret,
                        resumable: false,
                        body: crate::BodyRef::Getter(k),
                        brain,
                        world: true,
                    }
                }
                HookMember::Fn(fi) => {
                    let f = &c.fns[fi];
                    Hook {
                        component: ci,
                        comp: c,
                        names: Vec::new(),
                        shape: u.shape,
                        qualified: f.qualified.clone(),
                        takes: f.params.first().map(|p| p.ty),
                        ret: f.ret,
                        resumable: f.waits,
                        body: crate::BodyRef::Fn(fi),
                        brain,
                        world: false,
                    }
                }
                HookMember::Setting(_) | HookMember::Var(_) => {
                    let name = match u.member {
                        HookMember::Setting(si) => &c.settings[si].name,
                        HookMember::Var(vi) => &c.vars[vi].name,
                        HookMember::Fn(_) => unreachable!(),
                    };
                    let qualified = format!("{}.{name}", c.name);
                    let Some(k) = getters.iter().position(|(_, b)| b.qualified == qualified) else {
                        continue;
                    };
                    Hook {
                        component: ci,
                        comp: c,
                        names: Vec::new(),
                        shape: u.shape,
                        qualified,
                        takes: None,
                        ret: getters[k].1.ret,
                        resumable: false,
                        body: crate::BodyRef::Getter(k),
                        brain,
                        world: false,
                    }
                }
            };
            add(hook, std::slice::from_ref(&u.written));
        }
        // What another mod's brain may name: a `pub` component's `pub` functions.
        if !c.is_attached() || !public(c) {
            continue;
        }
        for (fi, f) in c.fns.iter().enumerate() {
            let own = f.getter.is_none()
                && f.held.is_none()
                && f.default_of.is_none()
                && f.of_handler.is_none();
            if !f.public || !own || f.params.len() > 1 {
                continue;
            }
            // A brain hands a hook the entity it is about, and nothing else: a
            // function whose one value is anything else (`of(team: Team)`) is no hook
            // [base-lib-2]. A drop is an entity too: an `ItemDrop`, as the brain
            // check takes it for a drop the brain noticed.
            if f.params
                .first()
                .is_some_and(|p| !p.ty.is_carrier() && Some(p.ty) != drop)
            {
                continue;
            }
            let Some(shape) = shape_of(prelude, f.ret) else {
                continue;
            };
            let hook = Hook {
                component: ci,
                comp: c,
                names: Vec::new(),
                shape,
                qualified: f.qualified.clone(),
                takes: f.params.first().map(|p| p.ty),
                ret: f.ret,
                resumable: f.waits,
                body: crate::BodyRef::Fn(fi),
                brain: None,
                world: false,
            };
            add(hook, &[f.name.clone(), format!("{}.{}", c.name, f.name)]);
        }
    }
    out
}

/// What a hook's entry knows of the module around it.
pub struct EntryCx<'a, 'f> {
    pub frames: &'a [Frame<'f>],
    pub reach: Vec<usize>,
    pub touch: Touch,
    /// The task runtime's state (a task's entries).
    pub state: GlobalId,
    /// Every wait of the module's functions that wait, as `(function, site,
    /// layout)`: what a task's frames must be at.
    pub sites: &'a [(u32, u32, u64)],
    /// The host's code for a task that failed with no reason of its own (`other`).
    pub other: u16,
}

/// Where the entry's reading of the call is: the agent and its lasting id, the
/// target's case and its entity's handle (a hook is given entities only; a place
/// is read past), and the tick.
struct Call {
    /// The bundle the host lends for the call.
    bundle: Local,
    agent: Local,
    agent_id: Local,
    target_tag: Local,
    target: Local,
    now: Local,
}

/// `read_call(at) -> (agent, agent_id, target's case, target, now, after)`: a
/// `HookCallWire` read, shared by a mod's hook entries.
const READ_CALL: &str = "patina.hook.read_call";

/// [`READ_CALL`].
fn read_call_fn() -> Function {
    let mut b = FnBuilder::new(
        READ_CALL,
        vec![ValTy::I32],
        vec![
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
        ],
    );
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let agent = read_varint(&mut b, p);
    let agent_id = read_varint(&mut b, p);
    read_varint32(&mut b, p);
    let target_tag = read_varint32(&mut b, p);
    let target = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let is_entity = b.bin32(BinOp::Eq, l(target_tag), i32c(1));
    b.if_(l(is_entity), |b| {
        let h = read_varint(b, p);
        b.assign(target, Expr::Op(l(h)));
    });
    let is_point = b.bin32(BinOp::Eq, l(target_tag), i32c(2));
    b.if_(l(is_point), |b| {
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(24)));
    });
    let now = read_varint(&mut b, p);
    read_varint(&mut b, p);
    read_varint32(&mut b, p);
    b.ret(vec![
        l(agent),
        l(agent_id),
        l(target_tag),
        l(target),
        l(now),
        l(p),
    ]);
    b.finish()
}

/// Read a `HookCallWire` at `p`, advancing it, for a call on `bundle`.
fn read_call(m: &mut Module, b: &mut FnBuilder, p: Local, bundle: Local) -> Call {
    if m.function(READ_CALL).is_none() {
        m.functions.push(read_call_fn());
    }
    let r = b.call_fn(
        READ_CALL,
        vec![l(p)],
        &[
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
        ],
    );
    b.assign(p, Expr::Op(l(r[5])));
    Call {
        bundle,
        agent: r[0],
        agent_id: r[1],
        target_tag: r[2],
        target: r[3],
        now: r[4],
    }
}

/// Write `v` as a varint at `q`, advancing it.
fn put_varint(b: &mut FnBuilder, q: Local, v: Operand) {
    let next = b.call_fn(VARINT_WRITE, vec![l(q), v], &[ValTy::I32])[0];
    b.assign(q, Expr::Op(l(next)));
}

fn put_u8(b: &mut FnBuilder, q: Local, v: Operand) {
    b.store(MemTy::U8, l(q), 0, v);
    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
}

impl Glue<'_> {
    /// Fail the call in words, before anything runs.
    fn hook_fails(m: &mut Module, b: &mut FnBuilder, why: &str) {
        let (wp, wl) = (m.data(why.as_bytes().to_vec()), why.len() as i32);
        b.call_fn(
            crate::glue_ext::FAIL_HERE,
            vec![Operand::Data(wp), i32c(wl)],
            &[],
        );
    }

    /// Say a problem in words, a warning for the mod's creator; the call goes on.
    fn hook_warns(&self, m: &mut Module, b: &mut FnBuilder, words: &str) -> Result<(), String> {
        let iface = format!("manifold:core/diagnostics@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "log")?;
        let level = self.types.param_of(&iface, "log", "level")?;
        let warn = self.types.case(&level, "warn")?;
        let at = self.types.param_of(&iface, "log", "at")?;
        let none = self.types.case(&at, "none")?;
        let (wp, wl) = Self::text(m, words);
        let mut args = vec![i32c(warn as i32), wp, wl, i32c(none as i32)];
        args.extend(crate::glue::fill(vec![], &sig.params[args.len()..]));
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        Ok(())
    }

    /// The handle of the entity with lasting id `id` now, 0 when it is gone.
    fn handle_of(&self, m: &mut Module, b: &mut FnBuilder, id: Operand) -> Result<Local, String> {
        let entity = format!("manifold:entity/entity@{}", self.resolved.version);
        let (resolve, sig) = self.import(m, &entity, "resolve-id")?;
        let ret = self.types.result_of(&entity, "resolve-id")?;
        let (rpo, rok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&rok.ok_or("resolve-id gives nothing")?)?;
        let rr = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![id, l(rr)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        self.refuse_read(b, m, &ret, rr, "the entity could not be found")?;
        let some = b.load(MemTy::U8, l(rr), rpo);
        let h = b.load(MemTy::I64, l(rr), rpo + opt_po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| b.assign(h, Expr::Op(i64c(0))));
        Ok(h)
    }

    /// The checks before a hook's function runs on the call's agent: it carries
    /// the hook's component and what that needs (else the call fails in words),
    /// and the frames of what the function touches, loaded. Gives the frame table
    /// and the arguments: the table, the agent and its lasting id, and the brain's
    /// entity for a function that takes one.
    fn hook_open(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        h: &Hook<'_>,
        cx: &EntryCx<'_, '_>,
        call: &Call,
        given: bool,
    ) -> Result<(Local, Vec<Operand>), String> {
        let bundle = call.bundle;
        for (k, &c) in cx.reach.iter().enumerate() {
            let why = match (k, &h.brain) {
                (0, Some(brain)) => format!(
                    "the {brain}'s brain names `{}`, but this creature has no `{}`",
                    h.names.first().map_or("", |n| n.as_str()),
                    h.comp.name
                ),
                (0, None) => format!(
                    "a brain names `{}`, but this creature has no `{}`",
                    h.names.first().map_or("", |n| n.as_str()),
                    h.comp.name
                ),
                _ => format!(
                    "the creature has no {}, which {} needs",
                    cx.frames[c].component.name, h.comp.name
                ),
            };
            let present = self.carries(b, cx.frames, c, l(bundle), l(call.agent));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| Self::hook_fails(m, b, &why));
        }
        let ctx =
            self.open_frames_touching(b, cx.frames, &cx.reach, &cx.touch, l(bundle), l(call.agent));
        let mut args = vec![l(ctx), l(call.agent), l(call.agent_id)];
        // A task's resume and stop find its parameters in its frame.
        if h.takes.is_some() && given {
            // The brain's entity: its handle from the call, its lasting id asked.
            let not_one = b.bin32(BinOp::Ne, l(call.target_tag), i32c(1));
            let why = format!(
                "`{}` takes an entity, and the brain gave it none",
                h.qualified
            );
            b.if_(l(not_one), |b| Self::hook_fails(m, b, &why));
            let id = self.lasting_id(m, b, l(call.target))?;
            args.push(l(call.target));
            args.push(l(id));
        }
        Ok((ctx, args))
    }

    /// A target's answer, `HookTargetWire`, written at `q` from `v`, a value of
    /// type `ty`: an entity by its handle, a place by its three coordinates, none.
    fn target_wire(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        q: Local,
        ty: Ty,
        v: &[Local],
    ) -> Result<(), String> {
        let entity = |b: &mut FnBuilder, h: Local| {
            let none = b.un(UnOp::Eqz, ValTy::I64, l(h));
            b.if_else(
                l(none),
                |b| put_u8(b, q, i32c(0)),
                |b| {
                    put_u8(b, q, i32c(1));
                    put_varint(b, q, l(h));
                },
            );
        };
        match ty {
            Ty::Opt(t) if !t.has_niche() => {
                let mut inner = Ok(());
                b.if_else(
                    l(v[0]),
                    |b| inner = self.target_wire(m, b, q, *t, &v[1..]),
                    |b| put_u8(b, q, i32c(0)),
                );
                inner
            }
            Ty::Opt(t) => self.target_wire(m, b, q, *t, v),
            // A player is their body.
            t if t.is_narrowed() => {
                entity(b, v[3]);
                Ok(())
            }
            Ty::Host(h) if h.repr.is_layout("point") => {
                put_u8(b, q, i32c(2));
                for x in &v[..3] {
                    b.store(MemTy::F64, l(q), 0, l(*x));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(8)));
                }
                Ok(())
            }
            // A placed thing, by its lasting id: its entity now.
            Ty::Host(h) if h.repr == Repr::Placed => {
                let handle = self.handle_of(m, b, l(v[0]))?;
                entity(b, handle);
                Ok(())
            }
            _ => {
                entity(b, v[0]);
                Ok(())
            }
        }
    }

    /// `patina.hook.<function>#hook(bundle, args, len) -> (bytes, len)`: a
    /// score's, a condition's or a target's call.
    pub fn hook_entry(
        &self,
        m: &mut Module,
        h: &Hook<'_>,
        cx: &EntryCx<'_, '_>,
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            h.entry_name(Part::Hook),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, args) = (b.param(0), b.param(1));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let call = read_call(m, &mut b, p, bundle);
        let (ctx, args) = self.hook_open(m, &mut b, h, cx, &call, true)?;
        let r = b.call_fn(&h.qualified, args, &patina_ir::lower::flat(h.ret));
        // Code that only works things out changes nothing [H3]; what a hook a
        // dependency's brain names may still have changed is written back.
        if cx.touch.writes_any(&cx.reach) {
            self.flush_touched(&mut b, &cx.reach, &cx.touch, ctx);
        }
        let buf = Self::alloc(&mut b, 48, 8);
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        match h.shape {
            SlotShape::Score => {
                put_u8(&mut b, q, i32c(0));
                let x = match h.ret {
                    Ty::Int => b.un(UnOp::I64ToF64, ValTy::I64, l(r[0])),
                    _ => r[0],
                };
                let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(x));
                b.store(MemTy::I32, l(q), 0, l(bits));
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(4)));
            }
            SlotShape::Condition => {
                put_u8(&mut b, q, i32c(1));
                let yes = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
                put_u8(&mut b, q, l(yes));
            }
            _ => {
                put_u8(&mut b, q, i32c(2));
                self.target_wire(m, &mut b, q, h.ret, &r)?;
            }
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        b.ret(vec![l(buf), l(len)]);
        Ok(b.finish())
    }

    /// The functions a mod's task hooks share, made once: the task runtime's state
    /// for a call ([`HOOK_STATE`]), a task's answer ([`HOOK_ANSWER`]) and whether
    /// its frames fit this code ([`HOOK_FIT`]).
    fn task_shared(&self, m: &mut Module, cx: &EntryCx<'_, '_>) -> Result<(), String> {
        if m.function(HOOK_STATE).is_some() {
            return Ok(());
        }
        // `state(now, frames, count, cancelled) -> where pushed frames go`: its
        // frames (none for a start), the tick, the world's rate.
        let time = format!("manifold:world/world-time@{}", self.resolved.version);
        let (rate, _) = self.import(m, &time, "tick-rate")?;
        let mut b = FnBuilder::new(
            HOOK_STATE,
            vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (now, inp, n, c) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let st = self.alloc_state(&mut b);
        b.emit(Inst::SetGlobal(cx.state, l(st)));
        b.store(MemTy::I64, l(st), 40, l(now));
        let r = b.call(rate, vec![], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(st), 48, l(r));
        let outp = begin_resume(&mut b, st, inp, n, c);
        b.ret(vec![l(outp)]);
        m.functions.push(b.finish());
        // `answer(prefix, status, case, reason) -> (bytes, len)`.
        let mut b = FnBuilder::new(
            HOOK_ANSWER,
            vec![ValTy::I32; 4],
            vec![ValTy::I32, ValTy::I32],
        );
        let (prefix, status, case, reason) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let st = b.set(ValTy::I32, Expr::Op(Operand::Global(cx.state)));
        let outp = b.load(MemTy::I32, l(st), 12);
        let (out, len) = Self::task_answer(&mut b, l(prefix), cx.state, status, case, reason, outp);
        b.ret(vec![l(out), l(len)]);
        m.functions.push(b.finish());
        // `fit(frames, count) -> bool`.
        let mut b = FnBuilder::new(HOOK_FIT, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
        let (inp, n) = (b.param(0), b.param(1));
        let fit = Self::frames_fit(m, &mut b, cx, inp, n);
        b.ret(vec![l(fit)]);
        m.functions.push(b.finish());
        Ok(())
    }

    /// Call the task's function: fresh (a start) or resuming its frames. Gives
    /// its status (1: paused at a wait; 0 for one that never waits) and its
    /// `Outcome`'s case and reason.
    fn task_call(
        &self,
        b: &mut FnBuilder,
        h: &Hook<'_>,
        cx: &EntryCx<'_, '_>,
        ctx: Local,
        mut args: Vec<Operand>,
        resume: bool,
    ) -> (Local, Local, Local) {
        if resume {
            // The function's own parameters are in its frame.
            args.truncate(3);
            if let Some(t) = h.takes {
                args.extend(patina_ir::lower::flat(t).into_iter().map(zero_op));
            }
        }
        let mut results = Vec::new();
        if h.resumable {
            args.push(i32c(i32::from(resume)));
            results.push(ValTy::I32);
        }
        results.extend(patina_ir::lower::flat(h.ret));
        let r = b.call_fn(&h.qualified, args, &results);
        if cx.touch.writes_any(&cx.reach) {
            self.flush_touched(b, &cx.reach, &cx.touch, ctx);
        }
        let k = usize::from(h.resumable);
        let status = match h.resumable {
            true => r[0],
            false => b.set(ValTy::I32, Expr::Op(i32c(0))),
        };
        (status, r[k], r[k + 1])
    }

    /// A task's answer: `prefix` (`Started` or `Resumed`), then its poll
    /// (`TaskPollWire`): paused with its frames and wake, or ended with its
    /// `Outcome`. Its bytes and length.
    fn task_answer(
        b: &mut FnBuilder,
        prefix: Operand,
        state: GlobalId,
        status: Local,
        case: Local,
        reason: Local,
        outp: Local,
    ) -> (Local, Local) {
        let out = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let len = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let paused = b.bin32(BinOp::Eq, l(status), i32c(1));
        b.if_else(
            l(paused),
            |b| {
                let s = b.set(ValTy::I32, Expr::Op(Operand::Global(state)));
                let (blob, blen) = Self::frames_blob(b, s, outp);
                let room = b.bin32(BinOp::Add, l(blen), i32c(32));
                let buf = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![l(room), i32c(8)],
                    &[ValTy::I32],
                )[0];
                let q = b.set(ValTy::I32, Expr::Op(l(buf)));
                put_u8(b, q, prefix.clone());
                put_u8(b, q, i32c(0));
                let blen64 = b.un(UnOp::ExtendU, ValTy::I32, l(blen));
                put_varint(b, q, l(blen64));
                b.emit(Inst::Copy {
                    dst: l(q),
                    src: l(blob),
                    len: l(blen),
                });
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(blen)));
                let wake = b.load(MemTy::I64, l(s), 32);
                put_varint(b, q, l(wake));
                b.assign(out, Expr::Op(l(buf)));
                b.assign(len, Expr::Bin(BinOp::Sub, ValTy::I32, l(q), l(buf)));
            },
            |b| {
                let buf = Self::alloc(b, 16, 8);
                let q = b.set(ValTy::I32, Expr::Op(l(buf)));
                put_u8(b, q, prefix.clone());
                let failed = b.bin32(BinOp::Ne, l(case), i32c(0));
                b.if_else(
                    l(failed),
                    |b| {
                        put_u8(b, q, i32c(2));
                        let r64 = b.un(UnOp::ExtendU, ValTy::I32, l(reason));
                        put_varint(b, q, l(r64));
                    },
                    |b| put_u8(b, q, i32c(1)),
                );
                b.assign(out, Expr::Op(l(buf)));
                b.assign(len, Expr::Bin(BinOp::Sub, ValTy::I32, l(q), l(buf)));
            },
        );
        (out, len)
    }

    /// The bytes a paused task hands the engine to keep: the tick it wakes at,
    /// then its stack in the engine's task encoding (how many frames, then each,
    /// outermost first: its function, site, layout and values).
    fn frames_blob(b: &mut FnBuilder, s: Local, outp: Local) -> (Local, Local) {
        let n = b.load(MemTy::I32, l(s), 16);
        let size = b.set(ValTy::I32, Expr::Op(i32c(32)));
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(k), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(outp), l(off));
            let fl = b.load(MemTy::I32, l(e), 20);
            let add = b.bin32(BinOp::Add, l(fl), i32c(40));
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(add)));
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(1)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let wake = b.load(MemTy::I64, l(s), 32);
        put_varint(b, q, l(wake));
        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
        put_varint(b, q, l(n64));
        let k = b.set(ValTy::I32, Expr::Op(l(n)));
        b.loop_(|b| {
            b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, l(k), i32c(1)));
            let done = b.bin32(BinOp::LtS, l(k), i32c(0));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(outp), l(off));
            for (off, wide) in [(0u32, false), (4, false), (8, true)] {
                let x = if wide {
                    b.load(MemTy::I64, l(e), off)
                } else {
                    let x = b.load(MemTy::I32, l(e), off);
                    b.un(UnOp::ExtendU, ValTy::I32, l(x))
                };
                put_varint(b, q, l(x));
            }
            let fp = b.load(MemTy::I32, l(e), 16);
            let fl = b.load(MemTy::I32, l(e), 20);
            let fl64 = b.un(UnOp::ExtendU, ValTy::I32, l(fl));
            put_varint(b, q, l(fl64));
            b.emit(Inst::Copy {
                dst: l(q),
                src: l(fp),
                len: l(fl),
            });
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(fl)));
            b.emit(Inst::Br(0));
        });
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        (buf, len)
    }

    /// Whether every frame of a stack (as the resume state holds it) is at a wait
    /// this code has, keeping what it keeps there [M4].
    fn frames_fit(
        m: &mut Module,
        b: &mut FnBuilder,
        cx: &EntryCx<'_, '_>,
        inp: Local,
        n: Local,
    ) -> Local {
        let mut table = Vec::with_capacity(cx.sites.len() * 16);
        for (f, s, lay) in cx.sites {
            table.extend_from_slice(&f.to_le_bytes());
            table.extend_from_slice(&s.to_le_bytes());
            table.extend_from_slice(&lay.to_le_bytes());
        }
        let rows = cx.sites.len() as i32;
        let t = m.data(table);
        let fit = b.set(ValTy::I32, Expr::Op(i32c(1)));
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(k), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(inp), l(off));
            let (f, s, lay) = (
                b.load(MemTy::I32, l(e), 0),
                b.load(MemTy::I32, l(e), 4),
                b.load(MemTy::I64, l(e), 8),
            );
            let found = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(j), i32c(rows));
                b.emit(Inst::BrIf(l(done), 1));
                let roff = b.bin32(BinOp::Mul, l(j), i32c(16));
                let row = b.bin32(BinOp::Add, Operand::Data(t), l(roff));
                let rf = b.load(MemTy::I32, l(row), 0);
                let rs = b.load(MemTy::I32, l(row), 4);
                let rl = b.load(MemTy::I64, l(row), 8);
                let a = b.bin32(BinOp::Eq, l(rf), l(f));
                let c = b.bin32(BinOp::Eq, l(rs), l(s));
                let d = b.bin64(BinOp::Eq, l(rl), l(lay));
                let ac = b.bin32(BinOp::And, l(a), l(c));
                let all = b.bin32(BinOp::And, l(ac), l(d));
                b.assign(found, Expr::Bin(BinOp::Or, ValTy::I32, l(found), l(all)));
                b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                b.emit(Inst::Br(0));
            });
            b.assign(fit, Expr::Bin(BinOp::And, ValTy::I32, l(fit), l(found)));
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            b.emit(Inst::Br(0));
        });
        fit
    }

    /// `patina.hook.<function>#start|resume|stop(bundle, args, len) -> (bytes,
    /// len)`: a task's call (module docs).
    pub fn task_entry(
        &self,
        m: &mut Module,
        h: &Hook<'_>,
        cx: &EntryCx<'_, '_>,
        part: Part,
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            h.entry_name(part),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, args) = (b.param(0), b.param(1));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let call = read_call(m, &mut b, p, bundle);
        self.task_shared(m, cx)?;
        if part == Part::Start {
            b.call_fn(
                HOOK_STATE,
                vec![l(call.now), i32c(0), i32c(0), i32c(0)],
                &[ValTy::I32],
            );
            let (ctx, args) = self.hook_open(m, &mut b, h, cx, &call, true)?;
            let (status, case, reason) = self.task_call(&mut b, h, cx, ctx, args, false);
            let r = b.call_fn(
                HOOK_ANSWER,
                vec![i32c(6), l(status), l(case), l(reason)],
                &[ValTy::I32, ValTy::I32],
            );
            b.ret(vec![l(r[0]), l(r[1])]);
            return Ok(b.finish());
        }
        // A resume's or a stop's frames, as the task handed them back: the wake
        // tick, then the stack.
        let blen = read_varint32(&mut b, p);
        let blob = b.set(ValTy::I32, Expr::Op(l(p)));
        let wake = read_varint(&mut b, p);
        let (inp, nframes) = read_stack(&mut b, p);
        // Frames this code doesn't have (code reloaded under a waiting task) run
        // nothing: the task fails `other` (a stop: it stops), and the problem says
        // why.
        let fit = b.call_fn(HOOK_FIT, vec![l(inp), l(nframes)], &[ValTy::I32])[0];
        let unfit = b.un(UnOp::Eqz, ValTy::I32, l(fit));
        let words = format!(
            "`{}` was waiting when its code changed, at a wait the new code doesn't have as it was: it fails (`other`), and the brain chooses again; its `defer`s don't run",
            h.qualified
        );
        let other = i64::from(cx.other);
        let mut warned = Ok(());
        b.if_(l(unfit), |b| {
            warned = self.hook_warns(m, b, &words);
            let buf = Self::alloc(b, 16, 8);
            let q = b.set(ValTy::I32, Expr::Op(l(buf)));
            match part {
                Part::Stop => put_u8(b, q, i32c(5)),
                _ => {
                    put_u8(b, q, i32c(7));
                    put_u8(b, q, i32c(2));
                    put_varint(b, q, i64c(other));
                }
            }
            let len = b.bin32(BinOp::Sub, l(q), l(buf));
            b.ret(vec![l(buf), l(len)]);
        });
        warned?;
        if part == Part::Resume {
            // Asked before its wake: still waiting, the same frames, nothing run.
            let early = b.bin64(BinOp::LtS, l(call.now), l(wake));
            b.if_(l(early), |b| {
                let room = b.bin32(BinOp::Add, l(blen), i32c(32));
                let buf = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![l(room), i32c(8)],
                    &[ValTy::I32],
                )[0];
                let q = b.set(ValTy::I32, Expr::Op(l(buf)));
                put_u8(b, q, i32c(7));
                put_u8(b, q, i32c(0));
                let blen64 = b.un(UnOp::ExtendU, ValTy::I32, l(blen));
                put_varint(b, q, l(blen64));
                b.emit(Inst::Copy {
                    dst: l(q),
                    src: l(blob),
                    len: l(blen),
                });
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(blen)));
                put_varint(b, q, l(wake));
                let len = b.bin32(BinOp::Sub, l(q), l(buf));
                b.ret(vec![l(buf), l(len)]);
            });
        }
        b.call_fn(
            HOOK_STATE,
            vec![
                l(call.now),
                l(inp),
                l(nframes),
                i32c(i32::from(part == Part::Stop)),
            ],
            &[ValTy::I32],
        );
        let (ctx, args_v) = self.hook_open(m, &mut b, h, cx, &call, false)?;
        let (status, case, reason) = self.task_call(&mut b, h, cx, ctx, args_v, true);
        if part == Part::Stop {
            let buf = Self::alloc(&mut b, 8, 8);
            b.store(MemTy::U8, l(buf), 0, i32c(5));
            b.ret(vec![l(buf), i32c(1)]);
            return Ok(b.finish());
        }
        let r = b.call_fn(
            HOOK_ANSWER,
            vec![i32c(7), l(status), l(case), l(reason)],
            &[ValTy::I32, ValTy::I32],
        );
        b.ret(vec![l(r[0]), l(r[1])]);
        Ok(b.finish())
    }
}
