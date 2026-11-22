//! Paused calls on Manifold (guest-runtime §2, as built): the task runtime a
//! resumable function calls (`patina_ir::lower::task_rt`), `start`, the task
//! system that resumes due tasks, the world-event handler system, and the world's
//! host bindings (`world.tell`, `world.players.count`, the base library stand-ins).
//!
//! A task's record is the engine's (`manifold:core/tasks`). While one resumes, a
//! block of the call's heap holds the state the runtime functions share; its address
//! is a global:
//!
//! | Offset | Value |
//! |---|---|
//! | 0 | the frames being resumed: an array of 24-byte frames (function, site, layout, locals pointer, length) |
//! | 4 | how many |
//! | 8 | the next to resume |
//! | 12 | the frames pushed by pausing calls, innermost first, the same shape |
//! | 16 | how many |
//! | 20 | the task is being cancelled |
//! | 24 | the wake waits every tick |
//! | 32 | the wake's tick, -1 for none |
//! | 40 | the world's tick |
//! | 48 | ticks a second |
//!
//! A mod whose code pauses woken by a change to a part ([`Glue::watches`], I5)
//! has 16 more bytes for each of up to [`MAX_WATCHES`] watches (the entity's
//! lasting id, the part's type id) from [`WATCHES_AT`], and their count at
//! [`WATCH_COUNT`]. A wake set drops them.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{flat, task_rt};
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
};
use patina_sema::ComponentSig;

use crate::codec::{VARINT_WRITE, read_varint, read_varint32};
use crate::decls::type_id;
use crate::glue::{Frame, Glue, fill};

pub const SYSTEM_TASKS: &str = "patina_tasks";
pub const SYSTEM_WORLD: &str = "world_events";
pub const SPAWN: &str = "patina.task.spawn";
pub const TASK_CANCEL: &str = "patina.host.task.cancel";
pub const WORLD_TELL: &str = "patina.host.world.tell";
pub const PLAYERS_COUNT: &str = "patina.host.players.count";
/// `() -> i64`: `world-time.now-ms`, Unix milliseconds fixed for the tick [A8].
pub const NOW_MS: &str = "patina.host.now_ms";
pub const ZONE_ONLY_TEAM: &str = "patina.host.zone.only_team";
pub(crate) const FIND_BODY: &str = "patina.host.find_body";
/// `(peer) -> (carrier handle, its lasting id)`: the carrier of the realm the
/// player at `peer` is in; (0, 0) when they are in none [O8; rung 13].
const REALM_CARRIER: &str = "patina.sys.realm_carrier";
pub(crate) const STATE_SIZE: i32 = 56;
/// Where a mod that watches keeps how many watches the wake being built has.
const WATCH_COUNT: u32 = 28;
/// Where its watches are, 16 bytes each.
const WATCHES_AT: i32 = 56;
/// The most a wake watches; past them, it comes every tick (as many as
/// `TaskWake.changed` takes).
const MAX_WATCHES: i32 = 16;
pub(crate) const FRAME: i32 = 24;
pub(crate) const MAX_FRAMES: i32 = 32;

/// A resumable function the task system can resume: its engine number, its
/// component and its parameters' flat types.
pub struct Resumable {
    pub fid: u32,
    pub qualified: String,
    pub component: usize,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
    pub label: u32,
}

/// A world event a component handles: which dispatch, by event.
pub struct WorldDispatch<'a> {
    pub component: usize,
    /// `HostEvent`'s variant index.
    pub variant: u32,
    pub handler: &'a patina_sema::HandlerSig,
    pub label: u32,
    pub reach: Vec<usize>,
}

fn st(b: &mut FnBuilder, g: GlobalId) -> Local {
    b.set(ValTy::I32, Expr::Op(Operand::Global(g)))
}

impl Glue<'_> {
    /// A task state block for a run of the task system or a hook: the watches'
    /// room too, with none, in a mod that watches [I5]; the events' room, none
    /// woken and none listed, in a mod that waits for events [I4c]. The two
    /// don't overlap: the watches end at 312, the events start at 320.
    pub(crate) fn alloc_state(&self, b: &mut FnBuilder) -> Local {
        if !self.watches && !self.events && !self.call_waits && !self.serves_waits {
            return Self::alloc(b, STATE_SIZE as u32, 8);
        }
        let size = match (self.call_waits || self.serves_waits, self.events) {
            (true, _) => crate::event_waits::STATE_WITH_SIGNALS,
            (false, true) => crate::event_waits::STATE_WITH_EVENTS,
            (false, false) => (WATCHES_AT + 16 * MAX_WATCHES) as u32,
        };
        let s = Self::alloc(b, size, 8);
        if self.watches {
            b.store(MemTy::I32, l(s), WATCH_COUNT, i32c(0));
        }
        if self.events {
            b.store(MemTy::I64, l(s), crate::event_waits::WOKE_KEY, i64c(0));
            b.store(MemTy::I32, l(s), crate::event_waits::EVENTS, i32c(0));
            b.store(MemTy::I32, l(s), crate::event_waits::GONES, i32c(0));
        }
        if self.call_waits {
            b.store(MemTy::I64, l(s), crate::event_waits::SIGNAL_KEY, i64c(0));
        }
        if self.serves_waits {
            b.store(MemTy::I32, l(s), crate::event_waits::ENDED, i32c(0));
        }
        s
    }

    /// A due task's `WokeBy`, read: whether it was cancelled ([`read_woke`]; in a
    /// mod that waits for events, the event too [I4c]).
    fn woke(&self, b: &mut FnBuilder, p: Local, s: Local) -> Local {
        // A signal a waiting call's result came on, kept for its site
        // [crossmod-1 W]; the reading below goes past it as before.
        if self.call_waits {
            self.read_woke_signal(b, p, s);
        }
        if self.events {
            self.read_woke_events(b, p, s)
        } else {
            read_woke(b, p)
        }
    }

    /// The task runtime: the functions a resumable function calls.
    pub fn task_runtime(&self, m: &mut Module, state: GlobalId) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();

        // next_frame() -> (site, locals)
        let mut b = FnBuilder::new(task_rt::NEXT_FRAME, vec![], vec![ValTy::I32, ValTy::I32]);
        let s = st(&mut b, state);
        let depth = b.load(MemTy::I32, l(s), 8);
        let n = b.load(MemTy::I32, l(s), 4);
        let past = b.bin32(BinOp::GeS, l(depth), l(n));
        b.if_(l(past), |b| b.ret(vec![i32c(0), i32c(0)]));
        let base = b.load(MemTy::I32, l(s), 0);
        let off = b.bin32(BinOp::Mul, l(depth), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(base), l(off));
        let next = b.bin32(BinOp::Add, l(depth), i32c(1));
        b.store(MemTy::I32, l(s), 8, l(next));
        let site = b.load(MemTy::I32, l(e), 4);
        let ptr = b.load(MemTy::I32, l(e), 16);
        b.ret(vec![l(site), l(ptr)]);
        out.push(b.finish());

        // push_frame(function, site, layout, ptr, len)
        let mut b = FnBuilder::new(
            task_rt::PUSH_FRAME,
            vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let s = st(&mut b, state);
        let n = b.load(MemTy::I32, l(s), 16);
        let full = b.bin32(BinOp::GeS, l(n), i32c(MAX_FRAMES));
        let (why, wlen) = (
            m.data(b"calls that wait are nested too deep (at most 32)".to_vec()),
            48,
        );
        b.if_(l(full), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(why), i32c(wlen)],
                &[],
            );
        });
        let base = b.load(MemTy::I32, l(s), 12);
        let off = b.bin32(BinOp::Mul, l(n), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(base), l(off));
        b.store(MemTy::I32, l(e), 0, l(b.param(0)));
        b.store(MemTy::I32, l(e), 4, l(b.param(1)));
        b.store(MemTy::I64, l(e), 8, l(b.param(2)));
        b.store(MemTy::I32, l(e), 16, l(b.param(3)));
        b.store(MemTy::I32, l(e), 20, l(b.param(4)));
        let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
        b.store(MemTy::I32, l(s), 16, l(n1));
        b.ret(vec![]);
        out.push(b.finish());

        // cancelling() -> i32, set_cancelling(i32)
        let mut b = FnBuilder::new(task_rt::CANCELLING, vec![], vec![ValTy::I32]);
        let s = st(&mut b, state);
        let c = b.load(MemTy::I32, l(s), 20);
        b.ret(vec![l(c)]);
        out.push(b.finish());
        let mut b = FnBuilder::new(task_rt::SET_CANCELLING, vec![ValTy::I32], vec![]);
        let s = st(&mut b, state);
        b.store(MemTy::I32, l(s), 20, l(b.param(0)));
        b.ret(vec![]);
        out.push(b.finish());

        // now() -> i64
        let mut b = FnBuilder::new(task_rt::NOW, vec![], vec![ValTy::I64]);
        let s = st(&mut b, state);
        let t = b.load(MemTy::I64, l(s), 40);
        b.ret(vec![l(t)]);
        out.push(b.finish());

        // ticks(seconds) -> i64: rounded at the world's rate, at least 0.
        let mut b = FnBuilder::new(task_rt::TICKS, vec![ValTy::F64], vec![ValTy::I64]);
        let s = st(&mut b, state);
        let rate = b.load(MemTy::I32, l(s), 48);
        let time = l(b.param(0));
        let t = crate::glue::ticks(
            &mut b,
            time,
            l(rate),
            crate::glue::Round::Nearest,
            0,
            i64::MAX,
        );
        b.ret(vec![l(t)]);
        out.push(b.finish());

        // wake_get() -> (at, every), wake_set(at, every)
        let mut b = FnBuilder::new(task_rt::WAKE_GET, vec![], vec![ValTy::I64, ValTy::I32]);
        let s = st(&mut b, state);
        let at = b.load(MemTy::I64, l(s), 32);
        let ev = b.load(MemTy::I32, l(s), 24);
        if self.watches || self.events {
            let mut ev = ev;
            if self.watches {
                // A wake that watches is one that comes every tick to a race that
                // rebuilds its wake over a call: the race sets its own, which drops
                // the call's watches, and polls the call as before [I5].
                let n = b.load(MemTy::I32, l(s), WATCH_COUNT);
                let some = b.bin32(BinOp::Ne, l(n), i32c(0));
                ev = b.bin32(BinOp::Or, l(ev), l(some));
            }
            if self.events {
                // A wake with events comes every tick to a race that rebuilds its
                // wake over a call: the race resumes the call each pass, and it
                // lists its events again [I4c].
                let n = b.load(MemTy::I32, l(s), crate::event_waits::EVENTS);
                let some = b.bin32(BinOp::Ne, l(n), i32c(0));
                ev = b.bin32(BinOp::Or, l(ev), l(some));
            }
            b.ret(vec![l(at), l(ev)]);
        } else {
            b.ret(vec![l(at), l(ev)]);
        }
        out.push(b.finish());
        let mut b = FnBuilder::new(task_rt::WAKE_SET, vec![ValTy::I64, ValTy::I32], vec![]);
        let s = st(&mut b, state);
        b.store(MemTy::I64, l(s), 32, l(b.param(0)));
        b.store(MemTy::I32, l(s), 24, l(b.param(1)));
        if self.watches {
            b.store(MemTy::I32, l(s), WATCH_COUNT, i32c(0));
        }
        b.ret(vec![]);
        out.push(b.finish());
        if self.watches {
            // watch(entity, part): one more watch, or every tick past the most.
            let mut b = FnBuilder::new(task_rt::WATCH, vec![ValTy::I64, ValTy::I64], vec![]);
            let s = st(&mut b, state);
            let n = b.load(MemTy::I32, l(s), WATCH_COUNT);
            let full = b.bin32(BinOp::GeS, l(n), i32c(MAX_WATCHES));
            b.if_(l(full), |b| {
                b.store(MemTy::I32, l(s), 24, i32c(1));
                b.ret(vec![]);
            });
            let off = b.bin32(BinOp::Mul, l(n), i32c(16));
            let off = b.bin32(BinOp::Add, l(off), i32c(WATCHES_AT));
            let e = b.bin32(BinOp::Add, l(s), l(off));
            b.store(MemTy::I64, l(e), 0, l(b.param(0)));
            b.store(MemTy::I64, l(e), 8, l(b.param(1)));
            let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
            b.store(MemTy::I32, l(s), WATCH_COUNT, l(n1));
            b.ret(vec![]);
            out.push(b.finish());
        }

        // keep_inner(): the frames below the cursor, pushed again innermost first.
        let mut b = FnBuilder::new(task_rt::KEEP_INNER, vec![], vec![]);
        let s = st(&mut b, state);
        let depth = b.load(MemTy::I32, l(s), 8);
        let i = b.load(MemTy::I32, l(s), 4);
        let base = b.load(MemTy::I32, l(s), 0);
        b.loop_(|b| {
            b.assign(i, Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)));
            let done = b.bin32(BinOp::LtS, l(i), l(depth));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(base), l(off));
            let f = b.load(MemTy::I32, l(e), 0);
            let site = b.load(MemTy::I32, l(e), 4);
            let lay = b.load(MemTy::I64, l(e), 8);
            let p = b.load(MemTy::I32, l(e), 16);
            let n = b.load(MemTy::I32, l(e), 20);
            b.call_fn(
                task_rt::PUSH_FRAME,
                vec![l(f), l(site), l(lay), l(p), l(n)],
                &[],
            );
            b.emit(Inst::Br(0));
        });
        b.ret(vec![]);
        out.push(b.finish());
        Ok(out)
    }

    fn tasks_if(&self) -> String {
        format!("manifold:core/tasks@{}", self.resolved.version)
    }

    /// `spawn(component, owner, function, site, layout, locals, len) -> task`: a task
    /// owned by component `component` (by index) of entity `owner`, its one frame the
    /// function's start [M3]. With `block_starts`, a block's code starts some: a
    /// task of a block type is owned by the run's cell instead [E6].
    pub fn spawn(
        &self,
        m: &mut Module,
        components: &[ComponentSig],
        block_starts: bool,
    ) -> Result<Function, String> {
        let iface = self.tasks_if();
        let (start, sig) = self.import(m, &iface, "start")?;
        let ret = self.types.result_of(&iface, "start")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let (why, wlen) = (m.data(b"the task could not be started".to_vec()), 29);
        let mut b = FnBuilder::new(
            SPAWN,
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I64],
        );
        let (ci, owner, fid, site, layout, ptr, len) = (
            b.param(0),
            b.param(1),
            b.param(2),
            b.param(3),
            b.param(4),
            b.param(5),
            b.param(6),
        );
        // A block's code starts a task owned by its cell [E6].
        let blocks: Vec<i32> = components
            .iter()
            .enumerate()
            .filter(|(_, c)| block_starts && c.is_block())
            .map(|(k, _)| k as i32)
            .collect();
        if !blocks.is_empty() {
            let is = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for k in &blocks {
                let e = b.bin32(BinOp::Eq, l(ci), i32c(*k));
                b.assign(is, Expr::Bin(BinOp::Or, ValTy::I32, l(is), l(e)));
            }
            b.if_(l(is), |b| {
                let r = b.call_fn(
                    crate::blocks::BLOCK_SPAWN,
                    vec![l(fid), l(site), l(layout), l(ptr), l(len)],
                    &[ValTy::I64],
                );
                b.ret(vec![l(r[0])]);
            });
        }
        // The owning component's base part's type id.
        let tid = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let items = components
            .iter()
            .any(|c| c.is_item())
            .then(|| self.item_global(m));
        for (k, c) in components.iter().enumerate() {
            let is = b.bin32(BinOp::Eq, l(ci), i32c(k as i32));
            let id = type_id(&format!("{}:{}", self.key_ns, crate::decls::snake(&c.name))) as i64;
            match items.filter(|_| c.is_item()) {
                // An item's task is owned by the item: its component's type id xor its
                // lasting identity, on its holder [items-1, I-E5].
                Some(g) => b.if_(l(is), |b| {
                    let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                    let identity = b.load(MemTy::I64, l(rec), crate::item_kinds::REC_IDENTITY);
                    b.assign(
                        tid,
                        Expr::Bin(BinOp::Xor, ValTy::I64, i64c(id), l(identity)),
                    );
                }),
                None => b.if_(l(is), |b| b.assign(tid, Expr::Op(i64c(id)))),
            }
        }
        // TaskSpawn { owner { entity, component }, stack: [frame] }
        let room = b.bin32(BinOp::Add, l(len), i32c(80));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(1)],
            &[ValTy::I32],
        )[0];
        let p = b.set(ValTy::I32, Expr::Op(l(buf)));
        let w = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        };
        w(&mut b, l(owner));
        w(&mut b, l(tid));
        w(&mut b, i64c(1));
        let f64_ = b.un(UnOp::ExtendU, ValTy::I32, l(fid));
        w(&mut b, l(f64_));
        let s64 = b.un(UnOp::ExtendU, ValTy::I32, l(site));
        w(&mut b, l(s64));
        w(&mut b, l(layout));
        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        w(&mut b, l(n64));
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(ptr),
            len: l(len),
        });
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(buf), l(total), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: start,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(why), i32c(wlen)],
                &[],
            );
        });
        let id = b.load(MemTy::I64, l(rp), po);
        b.ret(vec![l(id)]);
        Ok(b.finish())
    }

    /// `task.cancel()`: it resumes once more, cancelled, so its `defer`s run [M3].
    pub fn task_cancel(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.tasks_if();
        let (cancel, sig) = self.import(m, &iface, "cancel")?;
        let ret = self.types.result_of(&iface, "cancel")?;
        let mut b = FnBuilder::new(TASK_CANCEL, vec![ValTy::I64], vec![]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(b.param(0)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: cancel,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the call was not cancelled")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.sys.tasks(bundle)`: the task system (guest-runtime §2.2). It takes the
    /// mod's due tasks and resumes each in a nested run of its own: the owner's
    /// components into their frames, the outermost frame's function resumed, the
    /// state written back, then the task paused again or finished.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    pub fn task_system(
        &self,
        m: &mut Module,
        state: GlobalId,
        resumables: &[Resumable],
        frames: &[Frame<'_>],
        reaches: &[Vec<usize>],
        loads: &[WorldDispatch<'_>],
        item_defaults: &std::collections::BTreeMap<usize, Vec<Vec<u8>>>,
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let iface = self.tasks_if();
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let time = format!("manifold:world/world-time@{v}");
        let entity = format!("manifold:entity/entity@{v}");
        let (take, take_sig) = self.import(m, &iface, "take-due")?;
        let (pause, pause_sig) = self.import(m, &iface, "pause")?;
        let pause_on = match self.events {
            true => Some(self.import(m, &iface, "pause-on")?),
            false => None,
        };
        let (finish, finish_sig) = self.import(m, &iface, "finish")?;
        let pause_ret = self.types.result_of(&iface, "pause")?;
        let finish_ret = self.types.result_of(&iface, "finish")?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (rollback, _) = self.import(m, &journal, "rollback")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        let (tick, _) = self.import(m, &time, "tick")?;
        let (rate, _) = self.import(m, &time, "tick-rate")?;
        let (resolve, resolve_sig) = self.import(m, &entity, "resolve-id")?;
        let resolve_ret = self.types.result_of(&entity, "resolve-id")?;
        let (rpo, rok, _) = self.types.result_payload(&resolve_ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&rok.ok_or("resolve-id gives nothing")?)?;

        let mut b = FnBuilder::new("patina.sys.tasks", vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        self.no_timer_runs(&mut b);
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }
        let s = self.alloc_state(&mut b);
        b.emit(Inst::SetGlobal(state, l(s)));
        let now = b.call(tick, vec![], &[ValTy::I64])[0];
        b.store(MemTy::I64, l(s), 40, l(now));
        let r = b.call(rate, vec![], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(s), 48, l(r));
        // Paused calls the engine dropped (`take-lost`, `Vec<LostTask>`): each owner
        // whose component handles `load` hears it once, before the due tasks resume,
        // so it can restart what the call was doing [M4].
        if !loads.is_empty() {
            let (take_lost, lost_sig) = self.import(m, &iface, "take-lost")?;
            let tl = Self::alloc(&mut b, 8, 4);
            let args = vec![l(tl)];
            self.checked(&lost_sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: take_lost,
                args,
                results: vec![],
            });
            let lptr = b.load(MemTy::I32, l(tl), 0);
            let llen = b.load(MemTy::I32, l(tl), 4);
            let some = b.bin32(BinOp::Ne, l(llen), i32c(0));
            let mut failure: Result<(), String> = Ok(());
            b.if_(l(some), |b| {
                let q = b.set(ValTy::I32, Expr::Op(l(lptr)));
                let n = read_varint32(b, q);
                // The owners already told, as (entity, component) pairs.
                let room = b.bin32(BinOp::Mul, l(n), i32c(16));
                let room = b.bin32(BinOp::Add, l(room), i32c(16));
                let seen = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![l(room), i32c(8)],
                    &[ValTy::I32],
                )[0];
                let nseen = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeS, l(i), l(n));
                    b.emit(Inst::BrIf(l(done), 1));
                    b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                    let _task = read_varint(b, q);
                    let owner = read_varint(b, q);
                    let comp = read_varint(b, q);
                    let nframes = read_varint32(b, q);
                    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.loop_(|b| {
                        let done = b.bin32(BinOp::GeS, l(k), l(nframes));
                        b.emit(Inst::BrIf(l(done), 1));
                        read_varint(b, q);
                        read_varint(b, q);
                        read_varint(b, q);
                        let nl = read_varint32(b, q);
                        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(nl)));
                        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                        b.emit(Inst::Br(0));
                    });
                    // Told already?
                    let dup = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.loop_(|b| {
                        let done = b.bin32(BinOp::GeS, l(j), l(nseen));
                        b.emit(Inst::BrIf(l(done), 1));
                        let off = b.bin32(BinOp::Mul, l(j), i32c(16));
                        let e = b.bin32(BinOp::Add, l(seen), l(off));
                        let se = b.load(MemTy::I64, l(e), 0);
                        let sc = b.load(MemTy::I64, l(e), 8);
                        let a = b.bin64(BinOp::Eq, l(se), l(owner));
                        let c = b.bin64(BinOp::Eq, l(sc), l(comp));
                        let both = b.bin32(BinOp::And, l(a), l(c));
                        b.assign(dup, Expr::Bin(BinOp::Or, ValTy::I32, l(dup), l(both)));
                        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                        b.emit(Inst::Br(0));
                    });
                    let fresh = b.un(UnOp::Eqz, ValTy::I32, l(dup));
                    b.if_(l(fresh), |b| {
                        let off = b.bin32(BinOp::Mul, l(nseen), i32c(16));
                        let e = b.bin32(BinOp::Add, l(seen), l(off));
                        b.store(MemTy::I64, l(e), 0, l(owner));
                        b.store(MemTy::I64, l(e), 8, l(comp));
                        b.assign(nseen, Expr::Bin(BinOp::Add, ValTy::I32, l(nseen), i32c(1)));
                        // The owner's live handle; an owner that is gone hears nothing.
                        let rr = Self::alloc(b, self.types.size(&resolve_ret).max(16), 8);
                        let args = vec![l(owner), l(rr)];
                        if let Err(e) = self.checked_read(&resolve_sig, &args, b) {
                            failure = Err(e);
                        }
                        b.emit(Inst::Call {
                            callee: resolve.clone(),
                            args,
                            results: vec![],
                        });
                        if let Err(e) = self.refuse_read(
                            b,
                            m,
                            &resolve_ret,
                            rr,
                            "the paused call's owner could not be found",
                        ) {
                            failure = Err(e);
                        }
                        let live = b.load(MemTy::U8, l(rr), rpo);
                        let target = b.load(MemTy::I64, l(rr), rpo + opt_po);
                        b.if_(l(live), |b| {
                            for d in loads {
                                let tid = type_id(&format!(
                                    "{}:{}",
                                    self.key_ns,
                                    crate::decls::snake(&frames[d.component].component.name)
                                )) as i64;
                                let is = b.bin64(BinOp::Eq, l(comp), i64c(tid));
                                b.if_(l(is), |b| {
                                    b.call_fn(
                                        &world_dispatch_name(&frames[d.component], d),
                                        vec![
                                            l(handle),
                                            l(target),
                                            l(owner),
                                            i64c(0),
                                            i64c(0),
                                            i64c(0),
                                            i64c(0),
                                            i64c(0),
                                        ],
                                        &[],
                                    );
                                });
                            }
                        });
                    });
                    b.emit(Inst::Br(0));
                });
            });
            failure?;
        }
        let io = TaskImports {
            pause,
            pause_sig,
            pause_on,
            finish,
            finish_sig,
            pause_ret,
            finish_ret,
            begin,
            commit,
            rollback,
            enter,
            leave,
        };
        // A block's due tasks, each on its cell [E6].
        if resumables
            .iter()
            .any(|r| frames[r.component].component.is_block())
        {
            self.block_tasks(m, &mut b, &io, s, resumables, frames)?;
        }
        // The due tasks: `Vec<DueTask>`.
        let te = Self::alloc(&mut b, 8, 4);
        let args = fill(vec![i32c(0)], &take_sig.params[..take_sig.params.len() - 1]);
        let mut args = args;
        args.push(l(te));
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.call(io.begin.clone(), vec![], &[ValTy::I32]);
            let task = read_varint(b, p);
            let owner = read_varint(b, p);
            let comp = read_varint(b, p);
            let (inp, nframes) = read_stack(b, p);
            let cancelled = self.woke(b, p, s);
            // The task, for a waiting call's end; not ended yet [crossmod-1 W].
            if self.serves_waits {
                b.store(MemTy::I64, l(s), crate::event_waits::CURRENT_TASK, l(task));
                b.store(MemTy::I32, l(s), crate::event_waits::ENDED, i32c(0));
            }
            let outp = begin_resume(b, s, inp, nframes, cancelled);
            // The owner's live handle; a task whose owner is gone ends.
            let rr = Self::alloc(b, self.types.size(&resolve_ret).max(16), 8);
            let args = vec![l(owner), l(rr)];
            if let Err(e) = self.checked_read(&resolve_sig, &args, b) {
                failure = Err(e);
            }
            b.emit(Inst::Call {
                callee: resolve.clone(),
                args,
                results: vec![],
            });
            if let Err(e) = self.refuse_read(
                b,
                m,
                &resolve_ret,
                rr,
                "the paused call's owner could not be found",
            ) {
                failure = Err(e);
            }
            let live = b.load(MemTy::U8, l(rr), rpo);
            let target = b.load(MemTy::I64, l(rr), rpo + opt_po);
            let status = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let outer = b.load(MemTy::I32, l(inp), 0);
            b.if_(l(live), |b| {
                for (ri, res) in resumables.iter().enumerate() {
                    // A block's tasks are its cell's, resumed above.
                    if frames[res.component].component.is_block() {
                        continue;
                    }
                    // An item's tasks are the item's, on its holder [items-1, I-E5].
                    if frames[res.component].component.is_item() {
                        let defaults = item_defaults
                            .get(&res.component)
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        if let Err(e) = self.item_resume(
                            b, m, &io, res, frames, defaults, handle, target, owner, comp,
                            cancelled, status, outer,
                        ) {
                            failure = Err(e);
                        }
                        continue;
                    }
                    let is = b.bin32(BinOp::Eq, l(outer), i32c(res.fid as i32));
                    b.if_(l(is), |b| {
                        let reach = &reaches[ri];
                        // The component is gone: the task ends.
                        let present = self.carries(b, frames, reach[0], l(handle), l(target));
                        let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
                        b.if_(l(absent), |b| b.emit(Inst::Br(1)));
                        b.emit(Inst::Call {
                            callee: io.enter.clone(),
                            args: vec![i32c(res.label as i32), i64c(0)],
                            results: vec![],
                        });
                        let ctx = self.open_frames(b, frames, reach, l(handle), l(target));
                        let mut args = vec![l(ctx), l(target), l(owner)];
                        args.extend(res.params.iter().map(|t| zero_op(*t)));
                        args.push(i32c(1));
                        let mut rs = vec![ValTy::I32];
                        rs.extend(res.results.iter().copied());
                        let r = b.call_fn(&res.qualified, args, &rs);
                        b.assign(status, Expr::Op(l(r[0])));
                        // A waiting timer's task that ended, however it ended,
                        // lets its timer run again: its hidden var is let go [T5].
                        if let Some(slot) = timer_task_slot(&frames[res.component], &res.qualified)
                        {
                            let ended = b.bin32(BinOp::Ne, l(r[0]), i32c(1));
                            b.if_(l(ended), |b| {
                                let frame = b.load(
                                    MemTy::I32,
                                    l(ctx),
                                    patina_ir::lower::ctx_offset(res.component as u16),
                                );
                                b.store(MemTy::I64, l(frame), slot.offset, i64c(0));
                                if let Some(dirty) = frames[res.component].layout.dirty {
                                    let word = b.load(MemTy::I64, l(frame), dirty);
                                    let bit = patina_ir::frame::FrameLayout::dirty_bit(slot.var);
                                    let word = b.bin64(BinOp::Or, l(word), i64c(bit as i64));
                                    b.store(MemTy::I64, l(frame), dirty, l(word));
                                }
                            });
                        }
                        Self::flush_frames(b, ctx);
                        b.emit(Inst::Call {
                            callee: io.leave.clone(),
                            args: vec![i64c(0)],
                            results: vec![],
                        });
                    });
                }
            });
            if let Err(e) = self.settle(b, m, &io, s, task, status, outp) {
                failure = Err(e);
            }
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// One due task of an item, when its outermost frame is `res`'s: the item found
    /// on its holder (`target`, lasting id `owner`) by the identity its owner
    /// component carries (`comp` xor the item component's type id), its frame opened
    /// from its stack, the call resumed, and what it changed written back. An item
    /// that stopped being active ends the task, unless this is the resume that cleans
    /// up after it was cancelled: then its vars read their starting values and
    /// nothing is kept [items-1, I-E5].
    #[allow(clippy::too_many_arguments)]
    fn item_resume(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        io: &TaskImports,
        res: &Resumable,
        frames: &[Frame<'_>],
        defaults: &[Vec<u8>],
        handle: Local,
        target: Local,
        owner: Local,
        comp: Local,
        cancelled: Local,
        status: Local,
        outer: Local,
    ) -> Result<(), String> {
        use crate::item_kinds::{REC_IDENTITY, REC_SIZE};
        let fr = &frames[res.component];
        let kind = format!(
            "{}:{}",
            self.key_ns,
            crate::decls::snake(&fr.component.name)
        );
        let tid = type_id(&kind) as i64;
        let g = self.item_global(m);
        let is = b.bin32(BinOp::Eq, l(outer), i32c(res.fid as i32));
        let mut failure = Ok(());
        b.if_(l(is), |b| {
            let rec = Self::alloc(b, REC_SIZE, 8);
            for at in (0..REC_SIZE).step_by(8) {
                b.store(MemTy::I64, l(rec), at, i64c(0));
            }
            let identity = b.bin64(BinOp::Xor, l(comp), i64c(tid));
            let found = match self.item_find(m, b, &kind, target, owner, identity, rec) {
                Ok(f) => f,
                Err(e) => {
                    failure = Err(e);
                    return;
                }
            };
            b.store(MemTy::I64, l(rec), REC_IDENTITY, l(identity));
            let missing = b.un(UnOp::Eqz, ValTy::I32, l(found));
            let live = b.un(UnOp::Eqz, ValTy::I32, l(cancelled));
            let gone = b.bin32(BinOp::And, l(missing), l(live));
            b.if_(l(gone), |b| b.emit(Inst::Br(1)));
            b.emit(Inst::Call {
                callee: io.enter.clone(),
                args: vec![i32c(res.label as i32), i64c(0)],
                results: vec![],
            });
            let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
            b.emit(Inst::SetGlobal(g, l(rec)));
            match self.item_open(
                m,
                b,
                res.component,
                fr,
                &kind,
                rec,
                target,
                handle,
                defaults,
                Some(found),
                crate::item_kinds::ReadVia::Drafts,
            ) {
                Ok((ctx, frame, started)) => {
                    let mut args = vec![l(ctx), l(target), l(owner)];
                    args.extend(res.params.iter().map(|t| zero_op(*t)));
                    args.push(i32c(1));
                    let mut rs = vec![ValTy::I32];
                    rs.extend(res.results.iter().copied());
                    let r = b.call_fn(&res.qualified, args, &rs);
                    b.assign(status, Expr::Op(l(r[0])));
                    if let Err(e) = self.item_close(
                        m,
                        b,
                        fr.component,
                        rec,
                        frame,
                        &started,
                        Some(found),
                        crate::item_kinds::ReadVia::Drafts,
                    ) {
                        failure = Err(e);
                    }
                }
                Err(e) => failure = Err(e),
            }
            b.emit(Inst::SetGlobal(g, l(before)));
            b.emit(Inst::Call {
                callee: io.leave.clone(),
                args: vec![i64c(0)],
                results: vec![],
            });
        });
        failure
    }

    /// The end of a resumed stretch: the task paused again (`TaskPause { stack,
    /// wake }`, outermost frame first) or finished, then the stretch committed, or
    /// undone when the engine refused the pause.
    #[allow(clippy::too_many_arguments)]
    fn settle(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        io: &TaskImports,
        s: Local,
        task: Local,
        status: Local,
        outp: Local,
    ) -> Result<(), String> {
        let TaskImports {
            pause,
            pause_sig,
            pause_on,
            finish,
            finish_sig,
            pause_ret,
            finish_ret,
            commit,
            rollback,
            ..
        } = io;
        // Paused again: `TaskPause { stack, wake }`, outermost frame first.
        let paused = b.bin32(BinOp::Eq, l(status), i32c(1));
        let rp = Self::alloc(
            b,
            self.types
                .size(pause_ret)
                .max(self.types.size(finish_ret))
                .max(16),
            8,
        );
        let mut inner = Ok(());
        let mut inner2 = Ok(());
        b.if_else(
            l(paused),
            |b| {
                let n = b.load(MemTy::I32, l(s), 16);
                let size = b.set(ValTy::I32, Expr::Op(i32c(32)));
                if self.call_waits {
                    // A signal: its count and its key, varints of at most 11 bytes.
                    b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), i32c(11)));
                }
                if self.watches {
                    // Two varints of at most 10 bytes a watch, and its count.
                    let w = b.load(MemTy::I32, l(s), WATCH_COUNT);
                    let room = b.bin32(BinOp::Mul, l(w), i32c(20));
                    b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(room)));
                }
                if self.events {
                    // The entities whose going ends it: a varint of at most 10 bytes
                    // each, and their count [I4c].
                    let g = b.load(MemTy::I32, l(s), crate::event_waits::GONES);
                    let room = b.bin32(BinOp::Mul, l(g), i32c(10));
                    b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(room)));
                }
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
                let w = |b: &mut FnBuilder, v: Operand| {
                    let next = b.call_fn(VARINT_WRITE, vec![l(q), v], &[ValTy::I32])[0];
                    b.assign(q, Expr::Op(l(next)));
                };
                let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                w(b, l(n64));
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
                        w(b, l(x));
                    }
                    let fp = b.load(MemTy::I32, l(e), 16);
                    let fl = b.load(MemTy::I32, l(e), 20);
                    let fl64 = b.un(UnOp::ExtendU, ValTy::I32, l(fl));
                    w(b, l(fl64));
                    b.emit(Inst::Copy {
                        dst: l(q),
                        src: l(fp),
                        len: l(fl),
                    });
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(fl)));
                    b.emit(Inst::Br(0));
                });
                // TaskWake { at_tick, signals, gone, changed, every_tick }
                let at = b.load(MemTy::I64, l(s), 32);
                let has = b.bin64(BinOp::GeS, l(at), i64c(0));
                b.store(MemTy::U8, l(q), 0, l(has));
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                b.if_(l(has), |b| w(b, l(at)));
                // The signal a waiting call's result comes on [crossmod-1 W]; else
                // no signals [I4c].
                if self.call_waits {
                    crate::event_waits::write_signals(b, s, q);
                } else {
                    b.store(MemTy::U8, l(q), 0, i32c(0));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                }
                // The entities whose going ends it, in a mod that waits for
                // events [I4c]; else none.
                if self.events {
                    crate::event_waits::write_gones(b, s, q);
                } else {
                    b.store(MemTy::U8, l(q), 0, i32c(0));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                }
                // The changes watched, in a mod that watches [I5]; else none.
                if self.watches {
                    // changed: Vec<TaskWatch { entity, component }>, then none
                    // left for the next task's wake.
                    let n = b.load(MemTy::I32, l(s), WATCH_COUNT);
                    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                    w(b, l(n64));
                    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.loop_(|b| {
                        let done = b.bin32(BinOp::GeS, l(k), l(n));
                        b.emit(Inst::BrIf(l(done), 1));
                        let off = b.bin32(BinOp::Mul, l(k), i32c(16));
                        let off = b.bin32(BinOp::Add, l(off), i32c(WATCHES_AT));
                        let e = b.bin32(BinOp::Add, l(s), l(off));
                        let entity = b.load(MemTy::I64, l(e), 0);
                        w(b, l(entity));
                        let part = b.load(MemTy::I64, l(e), 8);
                        w(b, l(part));
                        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                        b.emit(Inst::Br(0));
                    });
                    b.store(MemTy::I32, l(s), WATCH_COUNT, i32c(0));
                } else {
                    b.store(MemTy::U8, l(q), 0, i32c(0));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                }
                let ev = b.load(MemTy::I32, l(s), 24);
                b.store(MemTy::U8, l(q), 0, l(ev));
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                let total = b.bin32(BinOp::Sub, l(q), l(buf));
                let args = vec![l(task), l(buf), l(total), l(rp)];
                if let Err(e) = self.checked_read(pause_sig, &args, b) {
                    inner = Err(e);
                }
                let plain = Inst::Call {
                    callee: pause.clone(),
                    args,
                    results: vec![],
                };
                match pause_on {
                    // A pause with events waits for them too (`pause-on`) [I4c].
                    Some((on, on_sig)) => {
                        let n = b.load(MemTy::I32, l(s), crate::event_waits::EVENTS);
                        let some = b.bin32(BinOp::Ne, l(n), i32c(0));
                        let mut on_call = Vec::new();
                        b.if_else(
                            l(some),
                            |b| {
                                let (ev, evn) = crate::event_waits::events_bytes(b, s);
                                let args = vec![l(task), l(buf), l(total), l(ev), l(evn), l(rp)];
                                if let Err(e) = self.checked_read(on_sig, &args, b) {
                                    on_call.push(e);
                                }
                                b.emit(Inst::Call {
                                    callee: on.clone(),
                                    args,
                                    results: vec![],
                                });
                            },
                            |b| b.emit(plain),
                        );
                        if let Some(e) = on_call.pop() {
                            inner = Err(e);
                        }
                    }
                    None => b.emit(plain),
                }
            },
            |b| {
                let args = vec![l(task), l(rp)];
                if let Err(e) = self.checked_read(finish_sig, &args, b) {
                    inner2 = Err(e);
                }
                let call = Inst::Call {
                    callee: finish.clone(),
                    args,
                    results: vec![],
                };
                // A task its code ended (`finish-waiting`) is over already
                // [crossmod-1 W].
                if self.serves_waits {
                    let ended = b.load(MemTy::I32, l(s), crate::event_waits::ENDED);
                    b.if_else(
                        l(ended),
                        |b| b.store(MemTy::U8, l(rp), 0, i32c(0)),
                        |b| b.emit(call),
                    );
                } else {
                    b.emit(call);
                }
            },
        );
        // A pause the engine refuses is the engine's to report: it has
        // cancelled the task and named the refused wait (the task comes back
        // once more, cancelled, to clean up). The stretch just resumed is
        // undone here and the loop goes on to the next due task: the run does
        // not fail, so one refusal is one problem and the other tasks of this
        // call keep their turn. An end the engine refuses is reported by
        // nobody else, so it fails the run, before its commit.
        let failed = b.load(MemTy::U8, l(rp), 0);
        let failed = b.bin32(BinOp::Ne, l(failed), i32c(0));
        let refused_pause = b.bin32(BinOp::And, l(paused), l(failed));
        let mut refusal = Ok(());
        b.if_else(
            l(refused_pause),
            |b| {
                b.call(rollback.clone(), vec![], &[ValTy::I32]);
            },
            |b| {
                let ended = b.un(UnOp::Eqz, ValTy::I32, l(paused));
                b.if_(l(ended), |b| {
                    refusal = self.refuse_unless_ok(b, m, finish_ret, rp, "the call could not end");
                });
                b.call(commit.clone(), vec![], &[ValTy::I32]);
            },
        );
        inner.and(inner2).and(refusal)
    }

    /// The due block tasks (`take-due-on-blocks`, `Vec<DueBlockTask>`), each resumed
    /// in a nested run of its own as an entity's is, its cell the run's `block`
    /// [E6]. A task whose cell no longer holds its type comes back once more,
    /// cancelled (`owner-gone`), so its `defer`s run.
    fn block_tasks(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        io: &TaskImports,
        s: Local,
        resumables: &[Resumable],
        frames: &[Frame<'_>],
    ) -> Result<(), String> {
        let iface = self.tasks_if();
        let (take, sig) = self.import(m, &iface, "take-due-on-blocks")?;
        let te = Self::alloc(b, 8, 4);
        let mut args = fill(vec![i32c(0)], &sig.params[..sig.params.len() - 1]);
        args.push(l(te));
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let any = b.bin32(BinOp::Ne, l(len), i32c(0));
        let mut failure: Result<(), String> = Ok(());
        b.if_(l(any), |b| {
            let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
            let count = read_varint32(b, p);
            let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(i), l(count));
                b.emit(Inst::BrIf(l(done), 1));
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                b.call(io.begin.clone(), vec![], &[ValTy::I32]);
                let task = read_varint(b, p);
                // `BlockOwner`: the cell, then its type.
                let cell = crate::blocks::read_owner_cell(b, p);
                let ty = read_varint32(b, p);
                let (inp, nframes) = read_stack(b, p);
                let cancelled = self.woke(b, p, s);
                let outp = begin_resume(b, s, inp, nframes, cancelled);
                let status = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let outer = b.load(MemTy::I32, l(inp), 0);
                for res in resumables {
                    if !frames[res.component].component.is_block() {
                        continue;
                    }
                    let is = b.bin32(BinOp::Eq, l(outer), i32c(res.fid as i32));
                    b.if_(l(is), |b| {
                        b.emit(Inst::Call {
                            callee: io.enter.clone(),
                            args: vec![i32c(res.label as i32), i64c(0)],
                            results: vec![],
                        });
                        let before = match self.enter_cell(m, b, cell, l(ty)) {
                            Ok(x) => x,
                            Err(e) => {
                                failure = Err(e);
                                return;
                            }
                        };
                        let subject = crate::blocks::cell_subject(b, cell);
                        // No entity: the cell is the run's, its settings its frame.
                        let ctx = match self.block_ctx(m, b, frames, res.component) {
                            Ok(ctx) => ctx,
                            Err(e) => {
                                failure = Err(e);
                                return;
                            }
                        };
                        let mut args = vec![ctx, i64c(0), l(subject)];
                        args.extend(res.params.iter().map(|t| zero_op(*t)));
                        args.push(i32c(1));
                        let mut rs = vec![ValTy::I32];
                        rs.extend(res.results.iter().copied());
                        let r = b.call_fn(&res.qualified, args, &rs);
                        b.assign(status, Expr::Op(l(r[0])));
                        let g = self.cell_global(m);
                        b.emit(Inst::SetGlobal(g, l(before)));
                        b.emit(Inst::Call {
                            callee: io.leave.clone(),
                            args: vec![i64c(0)],
                            results: vec![],
                        });
                    });
                }
                if let Err(e) = self.settle(b, m, io, s, task, status, outp) {
                    failure = Err(e);
                }
                b.emit(Inst::Br(0));
            });
        });
        failure
    }

    // ---- the world ----------------------------------------------------------------------

    /// `find_body(peer) -> (found, hi, lo, body, body_id)`: a connected player's
    /// durable id and body, by peer.
    pub(crate) fn find_body(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:entity/entity@{}", self.resolved.version);
        let ret = self.types.result_of(&iface, "players")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let list = ok.ok_or("players returns no list")?;
        let entry = self.types.list_element(&list)?;
        let entry_size = self.types.size(&entry);
        let (player_off, player_ref) = self.types.field(&entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;
        let (eid_off, _) = self.types.field(&entity_ref, "id")?;
        let mut b = FnBuilder::new(
            FIND_BODY,
            vec![ValTy::I64],
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let peer = b.param(0);
        let none = vec![i32c(0), i64c(0), i64c(0), i64c(0), i64c(0)];
        if self.resolved.player_lookup {
            let (found, e, at) = self.player_entry(
                m,
                &mut b,
                "player-by-peer",
                vec![l(peer)],
                "the player could not be found",
            )?;
            let not = b.un(UnOp::Eqz, ValTy::I32, l(found));
            let none2 = none.clone();
            b.if_(l(not), |b| b.ret(none2));
            let hi = b.load(MemTy::I64, l(e), at.high);
            let lo = b.load(MemTy::I64, l(e), at.low);
            let (ent, eid) = crate::world::body_of_entry(&mut b, e, at);
            b.ret(vec![i32c(1), l(hi), l(lo), l(ent), l(eid)]);
            return Ok(b.finish());
        }
        let (callee, sig) = self.import(m, &iface, "players")?;
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let args = vec![l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the players could not be read")?;
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let p = b.load(MemTy::I64, l(e), player_off + peer_off);
            let same = b.bin64(BinOp::Eq, l(p), l(peer));
            b.if_(l(same), |b| {
                let hi = b.load(MemTy::I64, l(e), player_off + id_off + hi_off);
                let lo = b.load(MemTy::I64, l(e), player_off + id_off + lo_off);
                let has = b.load(MemTy::U8, l(e), body_off);
                let ent = b.set(ValTy::I64, Expr::Op(i64c(0)));
                let eid = b.set(ValTy::I64, Expr::Op(i64c(0)));
                b.if_(l(has), |b| {
                    let x = b.load(MemTy::I64, l(e), body_off + body_po + entity_off);
                    let y = b.load(MemTy::I64, l(e), body_off + body_po + eid_off);
                    b.assign(ent, Expr::Op(l(x)));
                    b.assign(eid, Expr::Op(l(y)));
                });
                b.ret(vec![i32c(1), l(hi), l(lo), l(ent), l(eid)]);
            });
            b.emit(Inst::Br(0));
        });
        b.ret(none);
        Ok(b.finish())
    }

    /// `patina.sys.world(bundle)`: the handler system for world events (a player
    /// joined or left). Each record runs in its own nested run, on the world's
    /// carrier: the components there that handle the event hear it [M1, O8].
    pub fn world_system(
        &self,
        m: &mut Module,
        dispatches: &[WorldDispatch<'_>],
        frames: &[Frame<'_>],
    ) -> Result<Vec<Function>, String> {
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let spaces = format!("manifold:world/world-spaces@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let (handled, _) = self.import(m, &host_events, "handled")?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (carrier, carrier_sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let world_case = self.types.case(&scope, "world")?;
        let realm_case = self.types.case(&scope, "realm")?;
        let scope_flat = self.types.flat(&scope)?;
        let carrier_ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (cpo, _) = self.types.option_payload(&carrier_ret)?;
        // A carrier's lasting id: every world record is heard on one.
        self.carrier_id_fn(m)?;

        let mut out = vec![self.find_body(m)?];
        for d in dispatches {
            out.push(self.world_dispatch(m, d, frames)?);
        }

        let schemas = &self.bundle.schemas;
        let record = schemas.fields("HostEventRecord")?.to_vec();
        let mut skips = crate::codec::Skips::new(schemas);
        let mut b = FnBuilder::new("patina.sys.world", vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        self.no_timer_runs(&mut b);
        // The entity ops the apply pass refused since a system of the mod last ran
        // are logged by whichever runs next, not only by the entity-event system.
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }
        let te = Self::alloc(&mut b, 8, 4);
        let args = vec![l(te)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut failure: Result<(), String> = Ok(());
        let variants: Vec<u32> = {
            let mut v: Vec<u32> = dispatches.iter().map(|d| d.variant).collect();
            v.sort();
            v.dedup();
            v
        };
        // A player came into a realm (E6): heard on that realm's carrier.
        let entered = schemas
            .variant("HostEvent", "PlayerEnteredRealm")
            .ok()
            .map(|v| v.index)
            .filter(|e| variants.contains(e));
        // The sun came up or went down (`Dawn { space }`, `Dusk { space }`): heard
        // on that space's world carrier [A8; lang-core-3].
        let suns: Vec<u32> = ["Dawn", "Dusk"]
            .iter()
            .filter_map(|n| schemas.variant("HostEvent", n).ok().map(|v| v.index))
            .filter(|v| variants.contains(v))
            .collect();
        // A world opened or started closing (`WorldOpened`, `WorldClosing { space,
        // kind }`): heard on that world's own carrier. A world closed, and a player
        // moved between worlds (`WorldClosed`, `PlayerChangedSpace { peer, from, to }`):
        // on the experience's carrier [O8; experience-worlds].
        let own_worlds: Vec<u32> = ["WorldOpened", "WorldClosing"]
            .iter()
            .filter_map(|n| schemas.variant("HostEvent", n).ok().map(|v| v.index))
            .filter(|v| variants.contains(v))
            .collect();
        let closed_v = schemas
            .variant("HostEvent", "WorldClosed")
            .ok()
            .map(|v| v.index)
            .filter(|v| variants.contains(v));
        let moved_v = schemas
            .variant("HostEvent", "PlayerChangedSpace")
            .ok()
            .map(|v| v.index)
            .filter(|v| variants.contains(v));
        let experience_case = self.types.case(&scope, "experience")?;
        let worlds_event =
            |v: u32| own_worlds.contains(&v) || Some(v) == closed_v || Some(v) == moved_v;
        // A player joined or left a team: heard on the carrier of the realm the
        // player is in [Q4; rung 13].
        let teams: Vec<u32> = variants
            .iter()
            .copied()
            .filter(|v| self.resolved.team_events.contains(v))
            .collect();
        // A player joined: heard on the carrier of the realm the player is in and
        // on the world's, by whichever carries the component (each dispatch looks).
        // Another mod's data may list a component for either scope (a game lists
        // base's questbook for its realm), so only a component the mod's own data
        // lists for a realm's scope skips the world's [O8; rung 13; base-lib-4].
        let joined_variant = schemas
            .variant("HostEvent", "PlayerJoined")
            .ok()
            .map(|v| v.index);
        let in_realm = |d: &WorldDispatch<'_>| Some(d.variant) == joined_variant;
        let realm_only = |d: &WorldDispatch<'_>| {
            in_realm(d)
                && self
                    .realm_listed
                    .contains(&crate::decls::snake(&frames[d.component].component.name))
        };
        let realm_joined = dispatches.iter().any(in_realm);
        let on_world = dispatches.iter().any(|d| {
            Some(d.variant) != entered
                && !teams.contains(&d.variant)
                && !suns.contains(&d.variant)
                && !worlds_event(d.variant)
                && !realm_only(d)
        });
        if !teams.is_empty() || realm_joined {
            out.push(self.realm_carrier_fn(m)?);
        }
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            for f in &record {
                if f.name != "event" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                let tag = read_varint32(b, p);
                let ours = b.set(ValTy::I32, Expr::Op(i32c(0)));
                for &var in &variants {
                    let is = b.bin32(BinOp::Eq, l(tag), i32c(var as i32));
                    b.assign(ours, Expr::Bin(BinOp::Or, ValTy::I32, l(ours), l(is)));
                }
                let mut inner = Ok(());
                b.if_else(
                    l(ours),
                    |b| {
                        // A realm entry: built only where a handler hears one.
                        let joined_guard = entered.map(|ev| {
                            let is_entered = b.bin32(BinOp::Eq, l(tag), i32c(ev as i32));
                            b.if_(l(is_entered), |b| {
                                // `PlayerEnteredRealm { peer, player: [u8; 16], from, to }`:
                                // the player by their lasting id, on the carrier of the
                                // realm they came into.
                                let peer = read_varint(b, p);
                                let high = crate::requests::read_be64(b, p);
                                let low = crate::requests::read_be64(b, p);
                                let from = read_varint32(b, p);
                                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(from)));
                                let to = read_varint32(b, p);
                                let to_at = b.set(ValTy::I32, Expr::Op(l(p)));
                                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(to)));
                                let cr = Self::alloc(b, self.types.size(&carrier_ret).max(16), 8);
                                // The scope's payload slots are shared with `world`'s
                                // id: a slot the cases join to `i64` takes the name widened.
                                let wide = |b: &mut FnBuilder, x: Local, at: usize| -> Operand {
                                    if scope_flat.get(at) == Some(&ValTy::I64) {
                                        l(b.un(UnOp::ExtendU, ValTy::I32, l(x)))
                                    } else {
                                        l(x)
                                    }
                                };
                                let (to_ptr, to_len) = (wide(b, to_at, 1), wide(b, to, 2));
                                let mut args = fill(
                                    vec![i32c(realm_case as i32), to_ptr, to_len],
                                    &scope_flat,
                                );
                                args.push(l(cr));
                                if let Err(e) = self.checked_read(&carrier_sig, &args, b) {
                                    inner = Err(e);
                                }
                                b.emit(Inst::Call {
                                    callee: carrier.clone(),
                                    args,
                                    results: vec![],
                                });
                                let has = b.load(MemTy::U8, l(cr), 0);
                                b.if_(l(has), |b| {
                                    let target = b.load(MemTy::I64, l(cr), cpo);
                                    let tid = b.call_fn(
                                        crate::world::CARRIER_ID,
                                        vec![l(target)],
                                        &[ValTy::I64],
                                    )[0];
                                    let found = b.call_fn(
                                        FIND_BODY,
                                        vec![l(peer)],
                                        &[
                                            ValTy::I32,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                        ],
                                    );
                                    for d in
                                        dispatches.iter().filter(|d| Some(d.variant) == entered)
                                    {
                                        b.call_fn(
                                            &world_dispatch_name(&frames[d.component], d),
                                            vec![
                                                l(handle),
                                                l(target),
                                                l(tid),
                                                l(peer),
                                                l(high),
                                                l(low),
                                                l(found[3]),
                                                l(found[4]),
                                            ],
                                            &[],
                                        );
                                    }
                                });
                            });
                            b.un(UnOp::Eqz, ValTy::I32, l(is_entered))
                        });
                        // A team's: built only where a handler hears one.
                        let team_guard = (!teams.is_empty()).then(|| {
                            let is_team = b.set(ValTy::I32, Expr::Op(i32c(0)));
                            for &tv in &teams {
                                let is = b.bin32(BinOp::Eq, l(tag), i32c(tv as i32));
                                b.assign(
                                    is_team,
                                    Expr::Bin(BinOp::Or, ValTy::I32, l(is_team), l(is)),
                                );
                            }
                            b.if_(l(is_team), |b| {
                                // `TeamJoined { team, player: [u8; 16] }`, and `TeamLeft`.
                                let team = read_varint(b, p);
                                let high = crate::requests::read_be64(b, p);
                                let low = crate::requests::read_be64(b, p);
                                let found = b.call_fn(
                                    patina_ir::lower::task_rt::PLAYER_AGAIN,
                                    vec![l(high), l(low)],
                                    &[ValTy::I64; 3],
                                );
                                // A player who isn't here is in no realm.
                                let here = b.bin64(BinOp::Ne, l(found[0]), i64c(0));
                                b.if_(l(here), |b| {
                                    let r = b.call_fn(
                                        REALM_CARRIER,
                                        vec![l(found[0])],
                                        &[ValTy::I64, ValTy::I64],
                                    );
                                    let has = b.bin64(BinOp::Ne, l(r[0]), i64c(0));
                                    b.if_(l(has), |b| {
                                        for d in
                                            dispatches.iter().filter(|d| teams.contains(&d.variant))
                                        {
                                            let is =
                                                b.bin32(BinOp::Eq, l(tag), i32c(d.variant as i32));
                                            b.if_(l(is), |b| {
                                                b.call_fn(
                                                    &world_dispatch_name(&frames[d.component], d),
                                                    vec![
                                                        l(handle),
                                                        l(r[0]),
                                                        l(r[1]),
                                                        l(team),
                                                        l(found[0]),
                                                        l(high),
                                                        l(low),
                                                        l(found[1]),
                                                        l(found[2]),
                                                    ],
                                                    &[],
                                                );
                                            });
                                        }
                                    });
                                });
                            });
                            b.un(UnOp::Eqz, ValTy::I32, l(is_team))
                        });
                        let joined_guard = match (joined_guard, team_guard) {
                            (Some(a), Some(t)) => Some(b.bin32(BinOp::And, l(a), l(t))),
                            (a, t) => a.or(t),
                        };
                        // Dawn and dusk: built only where a handler hears one.
                        let sun_guard = (!suns.is_empty()).then(|| {
                            let is_sun = b.set(ValTy::I32, Expr::Op(i32c(0)));
                            for &sv in &suns {
                                let is = b.bin32(BinOp::Eq, l(tag), i32c(sv as i32));
                                b.assign(
                                    is_sun,
                                    Expr::Bin(BinOp::Or, ValTy::I32, l(is_sun), l(is)),
                                );
                            }
                            b.if_(l(is_sun), |b| {
                                let space = read_varint(b, p);
                                let high = b.set(ValTy::I64, Expr::Op(i64c(0)));
                                let rt = b.bin64(BinOp::Ne, l(space), i64c(0));
                                b.if_(l(rt), |b| b.assign(high, Expr::Op(i64c(1))));
                                let cr = Self::alloc(b, self.types.size(&carrier_ret).max(16), 8);
                                let mut args = fill(
                                    vec![i32c(world_case as i32), l(high), l(space)],
                                    &scope_flat,
                                );
                                args.push(l(cr));
                                if let Err(e) = self.checked_read(&carrier_sig, &args, b) {
                                    inner = Err(e);
                                }
                                b.emit(Inst::Call {
                                    callee: carrier.clone(),
                                    args,
                                    results: vec![],
                                });
                                let has = b.load(MemTy::U8, l(cr), 0);
                                b.if_(l(has), |b| {
                                    let target = b.load(MemTy::I64, l(cr), cpo);
                                    let tid = b.call_fn(
                                        crate::world::CARRIER_ID,
                                        vec![l(target)],
                                        &[ValTy::I64],
                                    )[0];
                                    for d in dispatches.iter().filter(|d| suns.contains(&d.variant))
                                    {
                                        let is = b.bin32(BinOp::Eq, l(tag), i32c(d.variant as i32));
                                        b.if_(l(is), |b| {
                                            b.call_fn(
                                                &world_dispatch_name(&frames[d.component], d),
                                                vec![
                                                    l(handle),
                                                    l(target),
                                                    l(tid),
                                                    i64c(0),
                                                    i64c(0),
                                                    i64c(0),
                                                    i64c(0),
                                                    i64c(0),
                                                ],
                                                &[],
                                            );
                                        });
                                    }
                                });
                            });
                            b.un(UnOp::Eqz, ValTy::I32, l(is_sun))
                        });
                        let joined_guard = match (joined_guard, sun_guard) {
                            (Some(a), Some(t)) => Some(b.bin32(BinOp::And, l(a), l(t))),
                            (a, t) => a.or(t),
                        };
                        // Worlds' events: built only where a handler hears one [O8;
                        // experience-worlds].
                        let world_guard = variants.iter().any(|v| worlds_event(*v)).then(|| {
                            let is_world = b.set(ValTy::I32, Expr::Op(i32c(0)));
                            for &wv in variants.iter().filter(|v| worlds_event(**v)) {
                                let is = b.bin32(BinOp::Eq, l(tag), i32c(wv as i32));
                                b.assign(
                                    is_world,
                                    Expr::Bin(BinOp::Or, ValTy::I32, l(is_world), l(is)),
                                );
                            }
                            let carrier_at = CarrierCall {
                                callee: &carrier,
                                sig: &carrier_sig,
                                flat: &scope_flat,
                                size: self.types.size(&carrier_ret).max(16),
                                po: cpo,
                            };
                            b.if_(l(is_world), |b| {
                                let dispatch =
                                    |b: &mut FnBuilder,
                                     target: Local,
                                     tid: Local,
                                     v: u32,
                                     tail: &[Operand]| {
                                        for d in dispatches.iter().filter(|d| d.variant == v) {
                                            let mut args = vec![l(handle), l(target), l(tid)];
                                            args.extend(tail.iter().cloned());
                                            b.call_fn(
                                                &world_dispatch_name(&frames[d.component], d),
                                                args,
                                                &[],
                                            );
                                        }
                                    };
                                let nobody = [i64c(0), i64c(0), i64c(0), i64c(0), i64c(0)];
                                for &wv in &own_worlds {
                                    let is = b.bin32(BinOp::Eq, l(tag), i32c(wv as i32));
                                    b.if_(l(is), |b| {
                                        // `{ space, kind }`: the kind is skipped.
                                        let space = read_varint(b, p);
                                        let n = read_varint32(b, p);
                                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                                        let high = b.set(ValTy::I64, Expr::Op(i64c(0)));
                                        let rt = b.bin64(BinOp::Ne, l(space), i64c(0));
                                        b.if_(l(rt), |b| b.assign(high, Expr::Op(i64c(1))));
                                        match self.carrier_call(
                                            b,
                                            &carrier_at,
                                            vec![i32c(world_case as i32), l(high), l(space)],
                                        ) {
                                            Ok((has, target, tid)) => b.if_(l(has), |b| {
                                                dispatch(b, target, tid, wv, &nobody)
                                            }),
                                            Err(e) => inner = Err(e),
                                        }
                                    });
                                }
                                if let Some(cv) = closed_v {
                                    let is = b.bin32(BinOp::Eq, l(tag), i32c(cv as i32));
                                    b.if_(l(is), |b| {
                                        let space = read_varint(b, p);
                                        let n = read_varint32(b, p);
                                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                                        let world = crate::worlds::handle_of_low(b, space);
                                        match self.carrier_call(
                                            b,
                                            &carrier_at,
                                            vec![i32c(experience_case as i32)],
                                        ) {
                                            Ok((has, target, tid)) => b.if_(l(has), |b| {
                                                let mut tail = nobody.to_vec();
                                                tail.extend([l(world), i64c(0)]);
                                                dispatch(b, target, tid, cv, &tail)
                                            }),
                                            Err(e) => inner = Err(e),
                                        }
                                    });
                                }
                                if let Some(mv) = moved_v {
                                    let is = b.bin32(BinOp::Eq, l(tag), i32c(mv as i32));
                                    b.if_(l(is), |b| {
                                        let peer = read_varint(b, p);
                                        let from = read_varint(b, p);
                                        let to = read_varint(b, p);
                                        let from = crate::worlds::handle_of_low(b, from);
                                        let to = crate::worlds::handle_of_low(b, to);
                                        match self.carrier_call(
                                            b,
                                            &carrier_at,
                                            vec![i32c(experience_case as i32)],
                                        ) {
                                            Ok((has, target, tid)) => b.if_(l(has), |b| {
                                                let found = b.call_fn(
                                                    FIND_BODY,
                                                    vec![l(peer)],
                                                    &[
                                                        ValTy::I32,
                                                        ValTy::I64,
                                                        ValTy::I64,
                                                        ValTy::I64,
                                                        ValTy::I64,
                                                    ],
                                                );
                                                let tail = [
                                                    l(peer),
                                                    l(found[1]),
                                                    l(found[2]),
                                                    l(found[3]),
                                                    l(found[4]),
                                                    l(from),
                                                    l(to),
                                                ];
                                                dispatch(b, target, tid, mv, &tail)
                                            }),
                                            Err(e) => inner = Err(e),
                                        }
                                    });
                                }
                            });
                            b.un(UnOp::Eqz, ValTy::I32, l(is_world))
                        });
                        let joined_guard = match (joined_guard, world_guard) {
                            (Some(a), Some(t)) => Some(b.bin32(BinOp::And, l(a), l(t))),
                            (a, t) => a.or(t),
                        };
                        let mut joined = |b: &mut FnBuilder| {
                            // `PlayerJoined { peer, player: [u8; 16], space }`.
                            let peer = read_varint(b, p);
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(16)));
                            let space = read_varint(b, p);
                            if on_world || !realm_joined {
                                let high = b.set(ValTy::I64, Expr::Op(i64c(0)));
                                let rt = b.bin64(BinOp::Ne, l(space), i64c(0));
                                b.if_(l(rt), |b| b.assign(high, Expr::Op(i64c(1))));
                                let cr = Self::alloc(b, self.types.size(&carrier_ret).max(16), 8);
                                let mut args = fill(
                                    vec![i32c(world_case as i32), l(high), l(space)],
                                    &scope_flat,
                                );
                                args.push(l(cr));
                                if let Err(e) = self.checked_read(&carrier_sig, &args, b) {
                                    inner = Err(e);
                                }
                                b.emit(Inst::Call {
                                    callee: carrier.clone(),
                                    args,
                                    results: vec![],
                                });
                                let has = b.load(MemTy::U8, l(cr), 0);
                                b.if_(l(has), |b| {
                                    let target = b.load(MemTy::I64, l(cr), cpo);
                                    let tid = b.call_fn(
                                        crate::world::CARRIER_ID,
                                        vec![l(target)],
                                        &[ValTy::I64],
                                    )[0];
                                    let found = b.call_fn(
                                        FIND_BODY,
                                        vec![l(peer)],
                                        &[
                                            ValTy::I32,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                        ],
                                    );
                                    for d in dispatches.iter().filter(|d| {
                                        Some(d.variant) != entered
                                            && !teams.contains(&d.variant)
                                            && !worlds_event(d.variant)
                                            && !realm_only(d)
                                    }) {
                                        let is = b.bin32(BinOp::Eq, l(tag), i32c(d.variant as i32));
                                        b.if_(l(is), |b| {
                                            b.call_fn(
                                                &world_dispatch_name(&frames[d.component], d),
                                                vec![
                                                    l(handle),
                                                    l(target),
                                                    l(tid),
                                                    l(peer),
                                                    l(found[1]),
                                                    l(found[2]),
                                                    l(found[3]),
                                                    l(found[4]),
                                                ],
                                                &[],
                                            );
                                        });
                                    }
                                });
                            }
                            // A realm component's: on the carrier of the realm the
                            // player is in.
                            if realm_joined {
                                let r = b.call_fn(
                                    REALM_CARRIER,
                                    vec![l(peer)],
                                    &[ValTy::I64, ValTy::I64],
                                );
                                let has = b.bin64(BinOp::Ne, l(r[0]), i64c(0));
                                b.if_(l(has), |b| {
                                    let found = b.call_fn(
                                        FIND_BODY,
                                        vec![l(peer)],
                                        &[
                                            ValTy::I32,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                            ValTy::I64,
                                        ],
                                    );
                                    for d in dispatches.iter().filter(|d| in_realm(d)) {
                                        let is = b.bin32(BinOp::Eq, l(tag), i32c(d.variant as i32));
                                        b.if_(l(is), |b| {
                                            b.call_fn(
                                                &world_dispatch_name(&frames[d.component], d),
                                                vec![
                                                    l(handle),
                                                    l(r[0]),
                                                    l(r[1]),
                                                    l(peer),
                                                    l(found[1]),
                                                    l(found[2]),
                                                    l(found[3]),
                                                    l(found[4]),
                                                ],
                                                &[],
                                            );
                                        });
                                    }
                                });
                            }
                        };
                        match joined_guard {
                            Some(g) => {
                                b.if_(l(g), joined);
                            }
                            None => joined(b),
                        }
                    },
                    // The inbox holds only the kinds the system declares, which it
                    // reads above; another's payload can't be walked [rung 13].
                    |b| {
                        b.call_fn(crate::codec::UNKNOWN, vec![], &[]);
                        b.emit(Inst::Trap);
                    },
                );
                if let Err(e) = inner {
                    failure = Err(e);
                }
            }
            b.emit(Inst::Call {
                callee: handled.clone(),
                args: vec![i32c(1)],
                results: vec![],
            });
            b.call(commit.clone(), vec![], &[ValTy::I32]);
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        out.extend(skips.finish()?);
        out.push(b.finish());
        Ok(out)
    }

    /// `scope-carrier` of the scope `values` name (its case, then its payload), in
    /// `b`: whether there is one, its handle and its lasting id [O8;
    /// experience-worlds].
    fn carrier_call(
        &self,
        b: &mut FnBuilder,
        at: &CarrierCall<'_>,
        values: Vec<Operand>,
    ) -> Result<(Local, Local, Local), String> {
        let cr = Self::alloc(b, at.size, 8);
        let mut args = fill(values, at.flat);
        args.push(l(cr));
        self.checked_read(at.sig, &args, b)?;
        b.emit(Inst::Call {
            callee: at.callee.clone(),
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(cr), 0);
        let target = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let tid = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let po = at.po;
        b.if_(l(has), |b| {
            let found = b.load(MemTy::I64, l(cr), po);
            let id = b.call_fn(crate::world::CARRIER_ID, vec![l(found)], &[ValTy::I64])[0];
            b.assign(target, Expr::Op(l(found)));
            b.assign(tid, Expr::Op(l(id)));
        });
        Ok((has, target, tid))
    }

    /// [`REALM_CARRIER`]: `realm-of-player`, the realm's `scope-carrier`, and the
    /// carrier's lasting id (`ref-of`).
    fn realm_carrier_fn(&self, m: &mut Module) -> Result<Function, String> {
        let v = &self.resolved.version;
        let spaces = format!("manifold:world/world-spaces@{v}");
        let (of, of_sig) = self.import(m, &spaces, "realm-of-player")?;
        let of_ret = self.types.result_of(&spaces, "realm-of-player")?;
        let (opo, _) = self.types.option_payload(&of_ret)?;
        let (carrier, carrier_sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let realm_case = self.types.case(&scope, "realm")?;
        let scope_flat = self.types.flat(&scope)?;
        let carrier_ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (cpo, _) = self.types.option_payload(&carrier_ret)?;
        self.carrier_id_fn(m)?;
        let mut b = FnBuilder::new(
            REALM_CARRIER,
            vec![ValTy::I64],
            vec![ValTy::I64, ValTy::I64],
        );
        let peer = b.param(0);
        let target = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let tid = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let or = Self::alloc(&mut b, self.types.size(&of_ret).max(16), 8);
        let args = vec![l(peer), l(or)];
        self.checked_read(&of_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(or), 0);
        let mut inner = Ok(());
        b.if_(l(has), |b| {
            let ptr = b.load(MemTy::I32, l(or), opo);
            let len = b.load(MemTy::I32, l(or), opo + 4);
            // A slot the scope's cases join to `i64` carries the name widened.
            let wide = |b: &mut FnBuilder, x: Local, at: usize| -> Operand {
                if scope_flat.get(at) == Some(&ValTy::I64) {
                    l(b.un(UnOp::ExtendU, ValTy::I32, l(x)))
                } else {
                    l(x)
                }
            };
            let (rp, rn) = (wide(b, ptr, 1), wide(b, len, 2));
            let cr = Self::alloc(b, self.types.size(&carrier_ret).max(16), 8);
            let mut args = fill(vec![i32c(realm_case as i32), rp, rn], &scope_flat);
            args.push(l(cr));
            if let Err(e) = self.checked_read(&carrier_sig, &args, b) {
                inner = Err(e);
            }
            b.emit(Inst::Call {
                callee: carrier,
                args,
                results: vec![],
            });
            let has = b.load(MemTy::U8, l(cr), 0);
            b.if_(l(has), |b| {
                let at = b.load(MemTy::I64, l(cr), cpo);
                let id = b.call_fn(crate::world::CARRIER_ID, vec![l(at)], &[ValTy::I64])[0];
                b.assign(target, Expr::Op(l(at)));
                b.assign(tid, Expr::Op(l(id)));
            });
        });
        inner?;
        b.ret(vec![l(target), l(tid)]);
        Ok(b.finish())
    }

    /// One world event of one component, on the carrier `target`: its handler, in
    /// a nested run, over the frames of what it reaches; changed vars written back.
    pub fn world_dispatch(
        &self,
        m: &mut Module,
        d: &WorldDispatch<'_>,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        // A team's event carries the team before the player [Q4; rung 13].
        let team = self.resolved.team_events.contains(&d.variant);
        // A world's closing names the world; a player's move, the two worlds, after
        // the player [O8; experience-worlds].
        let variant = |n: &str| {
            self.bundle
                .schemas
                .variant("HostEvent", n)
                .ok()
                .map(|v| v.index)
        };
        let closed = Some(d.variant) == variant("WorldClosed");
        let moved = Some(d.variant) == variant("PlayerChangedSpace");
        let worlds = closed || moved;
        let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64];
        params.extend([ValTy::I64; 5]);
        if team {
            params.push(ValTy::I64);
        }
        if worlds {
            params.extend([ValTy::I64; 2]);
        }
        let mut b = FnBuilder::new(world_dispatch_name(&frames[d.component], d), params, vec![]);
        let (handle, target, tid) = (b.param(0), b.param(1), b.param(2));
        let first = if team { 4 } else { 3 };
        let player: Vec<Operand> = (first..first + 5).map(|k| l(b.param(k))).collect();
        let team_value = team.then(|| l(b.param(3)));
        let world_values = worlds.then(|| [l(b.param(8)), l(b.param(9))]);
        for &c in &d.reach {
            let present = self.carries(&mut b, frames, c, l(handle), l(target));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| b.ret(vec![]));
        }
        b.call(begin, vec![], &[ValTy::I32]);
        b.emit(Inst::Call {
            callee: enter,
            args: vec![i32c(d.label as i32), i64c(0)],
            results: vec![],
        });
        let ctx = self.open_frames(&mut b, frames, &d.reach, l(handle), l(target));
        let mut args = vec![l(ctx), l(target), l(tid)];
        let named = d.handler.params.len();
        match (team_value, world_values) {
            // The team, then the player, as the handler names them.
            (Some(t), _) => {
                if named >= 1 {
                    args.push(t);
                }
                if named >= 2 {
                    args.extend(player);
                }
            }
            // The world that closed.
            (None, Some([w, _])) if closed => {
                if named >= 1 {
                    args.push(w);
                }
            }
            // The player, then the world they left and the one they came into.
            (None, Some([from, to])) => {
                if named >= 1 {
                    args.extend(player);
                }
                if named >= 2 {
                    args.push(from);
                }
                if named >= 3 {
                    args.push(to);
                }
            }
            (None, None) if named >= 1 => args.extend(player),
            (None, None) => {}
        }
        b.call_fn(&d.handler.qualified, args, &[]);
        Self::flush_frames(&mut b, ctx);
        b.emit(Inst::Call {
            callee: leave,
            args: vec![i64c(0)],
            results: vec![],
        });
        b.call(commit, vec![], &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// A world-space id for "this world": the save's own world, `{0, 0}`.
    fn default_space() -> [Operand; 2] {
        [i64c(0), i64c(0)]
    }

    /// `world.tell(text, as:)`: everyone in the world, in a style (`.chat` is none;
    /// the others are the base library's `base:<style>`) [M7; C11].
    pub fn world_tell(
        &self,
        m: &mut Module,
        iface: &str,
        func: &str,
        styles: &[String],
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, iface, func)?;
        let to = self.types.param_of(iface, func, "to")?;
        let space_case = self.types.case(&to, "space")?;
        let to_flat = self.types.flat(&to)?;
        let style_ty = self.types.param_of(iface, func, "style")?;
        let style_flat = self.types.flat(&style_ty)?;
        let lifetime = self.types.param_of(iface, func, "lifetime-ms")?;
        let lifetime_flat = self.types.flat(&lifetime)?;
        let ret = self.types.result_of(iface, func)?;
        let keys: Vec<Option<(patina_ir::DataId, i32)>> = styles
            .iter()
            .map(|s| {
                (s != "chat").then(|| {
                    let k = format!("base:{s}");
                    (m.data(k.as_bytes().to_vec()), k.len() as i32)
                })
            })
            .collect();

        // The text is the engine's message as it is: a key and its arguments,
        // translated on each player's machine [C11; screens-text-1].
        let mut b = FnBuilder::new(WORLD_TELL, vec![ValTy::I32, ValTy::I32, ValTy::I32], vec![]);
        let (buf, n, style) = (b.param(0), b.param(1), b.param(2));
        let (has, kp, kl) = (
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
        );
        for (i, k) in keys.iter().enumerate() {
            if let Some((d, kn)) = k {
                let is = b.bin32(BinOp::Eq, l(style), i32c(i as i32));
                let (d, kn) = (*d, *kn);
                b.if_(l(is), |b| {
                    b.assign(has, Expr::Op(i32c(1)));
                    b.assign(kp, Expr::Op(Operand::Data(d)));
                    b.assign(kl, Expr::Op(i32c(kn)));
                });
            }
        }
        let [hi, lo] = Self::default_space();
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = fill(vec![i32c(space_case as i32), hi, lo], &to_flat);
        args.extend([l(buf), l(n)]);
        args.extend(fill(vec![l(has), l(kp), l(kl)], &style_flat));
        args.extend(fill(vec![], &lifetime_flat));
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the message was not sent")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `world.players.count`: how many players are in the world.
    /// [`NOW_MS`]: the engine's real time, as it gives it.
    pub fn now_ms(&self, m: &mut Module, iface: &str, func: &str) -> Result<Function, String> {
        let (callee, sig) = self.import(m, iface, func)?;
        let mut b = FnBuilder::new(NOW_MS, vec![], vec![ValTy::I64]);
        self.checked(&sig, &[], &b)?;
        let r = b.call(callee, vec![], &[ValTy::I64])[0];
        b.ret(vec![l(r)]);
        Ok(b.finish())
    }

    pub fn players_count(
        &self,
        m: &mut Module,
        iface: &str,
        func: &str,
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, iface, func)?;
        let ret = self.types.result_of(iface, func)?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(PLAYERS_COUNT, vec![], vec![ValTy::I64]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let [hi, lo] = Self::default_space();
        let args = vec![hi, lo, l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the players could not be counted")?;
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
        b.ret(vec![l(n64)]);
        Ok(b.finish())
    }

    /// The base library stand-in `zone.only_team(Side) -> Team?`: the players
    /// standing within 3 m of the zone's placed thing on each axis, each on Red or
    /// Blue by their place in the host's list of players (even Red, odd Blue); their
    /// side when they all share one, else `none` (-1).
    pub fn zone_only_team(&self, m: &mut Module) -> Result<Function, String> {
        let v = &self.resolved.version;
        let entity = format!("manifold:entity/entity@{v}");
        let (resolve, resolve_sig) = self.import(m, &entity, "resolve-id")?;
        let resolve_ret = self.types.result_of(&entity, "resolve-id")?;
        let (rpo, rok, _) = self.types.result_payload(&resolve_ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&rok.ok_or("resolve-id gives nothing")?)?;
        let (players, players_sig) = self.import(m, &entity, "players-in")?;
        let pret = self.types.result_of(&entity, "players-in")?;
        let (ppo, pok, _) = self.types.result_payload(&pret)?;
        let entry = self
            .types
            .list_element(&pok.ok_or("players-in gives nothing")?)?;
        let entry_size = self.types.size(&entry);
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (ent_off, _) = self.types.field(&entity_ref, "entity")?;
        let (read, read_sig) = self.import(m, &entity, "read-entities")?;
        let read_ret = self.types.result_of(&entity, "read-entities")?;
        let (rdpo, _, _) = self.types.result_payload(&read_ret)?;
        let (unset, unset_len) = (
            m.data(b"the zone isn't set: pick its placed thing in the viewport".to_vec()),
            57,
        );
        let (gone, gone_len) = (m.data(b"the zone's placed thing is gone".to_vec()), 31);
        let (unread, unread_len) = (m.data(b"the zone's players could not be read".to_vec()), 36);
        let (noplace, noplace_len) = (m.data(b"the zone's placed thing has no place".to_vec()), 36);

        let mut b = FnBuilder::new(ZONE_ONLY_TEAM, vec![ValTy::I64], vec![ValTy::I32]);
        let zone = b.param(0);
        let is_unset = b.bin64(BinOp::Eq, l(zone), i64c(0));
        b.if_(l(is_unset), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(unset), i32c(unset_len)],
                &[],
            );
        });
        let rr = Self::alloc(&mut b, self.types.size(&resolve_ret).max(16), 8);
        let args = vec![l(zone), l(rr)];
        self.checked_read(&resolve_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), rpo);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(bad));
        let live = b.bin32(BinOp::And, l(ok), l(some));
        let dead = b.un(UnOp::Eqz, ValTy::I32, l(live));
        b.if_(l(dead), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(gone), i32c(gone_len)],
                &[],
            );
        });
        let zh = b.load(MemTy::I64, l(rr), rpo + opt_po);
        // The players.
        let pr = Self::alloc(&mut b, self.types.size(&pret).max(16), 8);
        let [hi, lo] = Self::default_space();
        let args = vec![hi, lo, l(pr)];
        self.checked_read(&players_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: players,
            args,
            results: vec![],
        });
        let pbad = b.load(MemTy::U8, l(pr), 0);
        b.if_(l(pbad), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(unread), i32c(unread_len)],
                &[],
            );
        });
        let list = b.load(MemTy::I32, l(pr), ppo);
        let n = b.load(MemTy::I32, l(pr), ppo + 4);
        // Handles: the zone's, then each player's body (0 for none).
        let room = b.bin32(BinOp::Add, l(n), i32c(1));
        let room = b.bin32(BinOp::Mul, l(room), i32c(8));
        let hs = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(8)],
            &[ValTy::I32],
        )[0];
        b.store(MemTy::I64, l(hs), 0, l(zh));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(list), l(at));
            let has = b.load(MemTy::U8, l(e), body_off);
            let h = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.if_(l(has), |b| {
                let x = b.load(MemTy::I64, l(e), body_off + body_po + ent_off);
                b.assign(h, Expr::Op(l(x)));
            });
            let slot = b.bin32(BinOp::Add, l(i), i32c(1));
            let slot = b.bin32(BinOp::Mul, l(slot), i32c(8));
            let dst = b.bin32(BinOp::Add, l(hs), l(slot));
            b.store(MemTy::I64, l(dst), 0, l(h));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let rd = Self::alloc(&mut b, self.types.size(&read_ret).max(16), 8);
        let hn = b.bin32(BinOp::Add, l(n), i32c(1));
        let hbytes = b.bin32(BinOp::Mul, l(hn), i32c(8));
        // fields: pose (bit 0)
        let args = vec![l(hs), l(hbytes), i32c(1), l(rd)];
        self.checked_read(&read_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let rbad = b.load(MemTy::U8, l(rd), 0);
        b.if_(l(rbad), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(unread), i32c(unread_len)],
                &[],
            );
        });
        let rows = b.load(MemTy::I32, l(rd), rdpo);
        // rows: u32 count, u32 spaces, 16 bytes a space, then 64-byte rows (24 header
        // + 40 pose).
        let rcount = b.load(MemTy::I32, l(rows), 0);
        let nsp = b.load(MemTy::I32, l(rows), 4);
        let sp = b.bin32(BinOp::Mul, l(nsp), i32c(16));
        let first = b.bin32(BinOp::Add, l(rows), i32c(8));
        let first = b.bin32(BinOp::Add, l(first), l(sp));
        // Where the handle `h`'s row is: its feet position, or 0.
        let pos_of = |b: &mut FnBuilder, h: Local| -> (Local, Local, Local, Local) {
            let found = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let (x, y, z) = (
                b.set(ValTy::F64, Expr::Op(Operand::F64(0))),
                b.set(ValTy::F64, Expr::Op(Operand::F64(0))),
                b.set(ValTy::F64, Expr::Op(Operand::F64(0))),
            );
            let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(j), l(rcount));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(j), i32c(64));
                let row = b.bin32(BinOp::Add, l(first), l(off));
                b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                let rh = b.load(MemTy::I64, l(row), 0);
                let same = b.bin64(BinOp::Eq, l(rh), l(h));
                b.if_(l(same), |b| {
                    let present = b.load(MemTy::I32, l(row), 16);
                    let pose = b.bin32(BinOp::And, l(present), i32c(1));
                    b.if_(l(pose), |b| {
                        let a = b.load(MemTy::F64, l(row), 32);
                        let c = b.load(MemTy::F64, l(row), 40);
                        let d = b.load(MemTy::F64, l(row), 48);
                        b.assign(x, Expr::Op(l(a)));
                        b.assign(y, Expr::Op(l(c)));
                        b.assign(z, Expr::Op(l(d)));
                        b.assign(found, Expr::Op(i32c(1)));
                    });
                    b.emit(Inst::Br(2));
                });
                b.emit(Inst::Br(0));
            });
            (found, x, y, z)
        };
        let (zf, zx, zy, zz) = pos_of(&mut b, zh);
        let zmissing = b.un(UnOp::Eqz, ValTy::I32, l(zf));
        b.if_(l(zmissing), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(noplace), i32c(noplace_len)],
                &[],
            );
        });
        let team = b.set(ValTy::I32, Expr::Op(i32c(-1)));
        let mixed = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let slot = b.bin32(BinOp::Add, l(i), i32c(1));
            let slot = b.bin32(BinOp::Mul, l(slot), i32c(8));
            let src = b.bin32(BinOp::Add, l(hs), l(slot));
            let h = b.load(MemTy::I64, l(src), 0);
            let side = b.bin32(BinOp::And, l(i), i32c(1));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let has = b.bin64(BinOp::Ne, l(h), i64c(0));
            b.if_(l(has), |b| {
                let (f, x, y, z) = pos_of(b, h);
                let mut near = f;
                for (a, c) in [(x, zx), (y, zy), (z, zz)] {
                    let d = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(a), l(c)));
                    let lo = b.set(
                        ValTy::I32,
                        Expr::Bin(
                            BinOp::GeS,
                            ValTy::F64,
                            l(d),
                            Operand::F64((-3.0f64).to_bits()),
                        ),
                    );
                    let hi = b.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::LeS, ValTy::F64, l(d), Operand::F64(3.0f64.to_bits())),
                    );
                    let both = b.bin32(BinOp::And, l(lo), l(hi));
                    near = b.bin32(BinOp::And, l(near), l(both));
                }
                b.if_(l(near), |b| {
                    let first = b.bin32(BinOp::LtS, l(team), i32c(0));
                    b.if_else(
                        l(first),
                        |b| b.assign(team, Expr::Op(l(side))),
                        |b| {
                            let other = b.bin32(BinOp::Ne, l(team), l(side));
                            b.if_(l(other), |b| b.assign(mixed, Expr::Op(i32c(1))));
                        },
                    );
                });
            });
            b.emit(Inst::Br(0));
        });
        b.if_(l(mixed), |b| b.ret(vec![i32c(-1)]));
        b.ret(vec![l(team)]);
        Ok(b.finish())
    }
}

/// What both loops of the task system call: the engine's task and journal
/// functions, and the diagnostics' run labels.
struct TaskImports {
    pause: patina_ir::Callee,
    pause_sig: patina_wasm::abi::CoreSig,
    /// `pause-on`, in a mod that waits for events [I4c].
    pause_on: Option<(patina_ir::Callee, patina_wasm::abi::CoreSig)>,
    finish: patina_ir::Callee,
    finish_sig: patina_wasm::abi::CoreSig,
    pause_ret: wit_parser::Type,
    finish_ret: wit_parser::Type,
    begin: patina_ir::Callee,
    commit: patina_ir::Callee,
    rollback: patina_ir::Callee,
    enter: patina_ir::Callee,
    leave: patina_ir::Callee,
}

/// A due task's stack at `p` (advancing it), outermost frame first: its frames
/// as the resume state holds them, and how many.
pub(crate) fn read_stack(b: &mut FnBuilder, p: Local) -> (Local, Local) {
    let nframes = read_varint32(b, p);
    let size = b.bin32(BinOp::Mul, l(nframes), i32c(FRAME));
    let size = b.bin32(BinOp::Add, l(size), i32c(FRAME));
    let inp = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(size), i32c(8)],
        &[ValTy::I32],
    )[0];
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(k), l(nframes));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(inp), l(off));
        let f = read_varint32(b, p);
        let site = read_varint32(b, p);
        let lay = read_varint(b, p);
        let n = read_varint32(b, p);
        b.store(MemTy::I32, l(e), 0, l(f));
        b.store(MemTy::I32, l(e), 4, l(site));
        b.store(MemTy::I64, l(e), 8, l(lay));
        b.store(MemTy::I32, l(e), 16, l(p));
        b.store(MemTy::I32, l(e), 20, l(n));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    (inp, nframes)
}

/// A due task's `WokeBy` at `p` (advancing it): whether it was cancelled.
fn read_woke(b: &mut FnBuilder, p: Local) -> Local {
    // `WokeBy`: its tag, then what it carries.
    let tag = read_varint32(b, p);
    for (t, skip) in [(1, 1), (3, 1), (6, 1)] {
        let is = b.bin32(BinOp::Eq, l(tag), i32c(t));
        b.if_(l(is), |b| {
            for _ in 0..skip {
                read_varint(b, p);
            }
        });
    }
    let is_signal = b.bin32(BinOp::Eq, l(tag), i32c(2));
    b.if_(l(is_signal), |b| {
        read_varint(b, p);
        let n = read_varint32(b, p);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
    });
    b.bin32(BinOp::Eq, l(tag), i32c(6))
}

/// The resume state for a due task's stack: its frames, none pushed yet, no
/// wake. Gives where the frames its pausing calls push go.
pub(crate) fn begin_resume(
    b: &mut FnBuilder,
    s: Local,
    inp: Local,
    nframes: Local,
    cancelled: Local,
) -> Local {
    b.store(MemTy::I32, l(s), 0, l(inp));
    b.store(MemTy::I32, l(s), 4, l(nframes));
    b.store(MemTy::I32, l(s), 8, i32c(0));
    let outp = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![i32c(FRAME * MAX_FRAMES), i32c(8)],
        &[ValTy::I32],
    )[0];
    b.store(MemTy::I32, l(s), 12, l(outp));
    b.store(MemTy::I32, l(s), 16, i32c(0));
    b.store(MemTy::I32, l(s), 20, l(cancelled));
    b.store(MemTy::I32, l(s), 24, i32c(0));
    b.store(MemTy::I64, l(s), 32, i64c(-1));
    outp
}

pub(crate) fn zero_op(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// The `variant` of a [`WorldDispatch`] that is a component's `on load` (a lost
/// paused call), not a world event.
pub const LOAD: u32 = u32::MAX;

/// What a call of `world-spaces.scope-carrier` needs (the import, its signature, the
/// scope's flat slots), and where its answer's entity is [O8; experience-worlds].
struct CarrierCall<'a> {
    callee: &'a patina_ir::Callee,
    sig: &'a patina_wasm::abi::CoreSig,
    flat: &'a [ValTy],
    size: u32,
    po: u32,
}

pub fn world_dispatch_name(frame: &Frame<'_>, d: &WorldDispatch<'_>) -> String {
    if d.variant == LOAD {
        return format!("patina.dispatch.{}.load", frame.component.name);
    }
    format!(
        "patina.dispatch.{}.world.{}",
        frame.component.name, d.variant
    )
}

/// A resumable function's flat parameters (after the frame table and entity).
pub fn resumable_params(f: &patina_sema::FnSig) -> Vec<ValTy> {
    let mut out = Vec::new();
    for p in &f.params {
        out.extend(flat(p.ty));
    }
    out
}

/// The slot of the hidden var a waiting timer keeps its task in, when `qualified`
/// is that task's function (`<timer>#body`) [T5].
pub(crate) fn timer_task_slot(
    frame: &Frame<'_>,
    qualified: &str,
) -> Option<patina_ir::frame::Slot> {
    let timer = qualified.strip_suffix("#body")?;
    let c = frame.component;
    c.handlers
        .iter()
        .find(|h| h.qualified == timer && h.every.is_some())?;
    let name = patina_sema::items::timer_task_var(timer);
    let var = c.vars.iter().position(|v| v.name == name)?;
    Some(frame.layout.var(var))
}

impl Glue<'_> {
    /// What a race of several calls asks of the task runtime [O4]: how many frames
    /// were pushed, keeping the next `n` frames to resume, and rewinding the last
    /// `n` pushed to be resumed next (before the rest).
    pub fn race_runtime(&self, state: GlobalId) -> Vec<Function> {
        let mut out = Vec::new();

        // pushed() -> i32
        let mut b = FnBuilder::new(task_rt::PUSHED, vec![], vec![ValTy::I32]);
        let s = st(&mut b, state);
        let n = b.load(MemTy::I32, l(s), 16);
        b.ret(vec![l(n)]);
        out.push(b.finish());

        // keep_next(n): the next n frames to resume, pushed again innermost first.
        let mut b = FnBuilder::new(task_rt::KEEP_NEXT, vec![ValTy::I32], vec![]);
        let s = st(&mut b, state);
        let depth = b.load(MemTy::I32, l(s), 8);
        let count = b.load(MemTy::I32, l(s), 4);
        let base = b.load(MemTy::I32, l(s), 0);
        let end = b.bin32(BinOp::Add, l(depth), l(b.param(0)));
        let end = b.set(ValTy::I32, Expr::Op(l(end)));
        let over = b.bin32(BinOp::GtS, l(end), l(count));
        b.if_(l(over), |b| b.assign(end, Expr::Op(l(count))));
        let i = b.set(ValTy::I32, Expr::Op(l(end)));
        b.loop_(|b| {
            b.assign(i, Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)));
            let done = b.bin32(BinOp::LtS, l(i), l(depth));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(base), l(off));
            let f = b.load(MemTy::I32, l(e), 0);
            let site = b.load(MemTy::I32, l(e), 4);
            let lay = b.load(MemTy::I64, l(e), 8);
            let p = b.load(MemTy::I32, l(e), 16);
            let n = b.load(MemTy::I32, l(e), 20);
            b.call_fn(
                task_rt::PUSH_FRAME,
                vec![l(f), l(site), l(lay), l(p), l(n)],
                &[],
            );
            b.emit(Inst::Br(0));
        });
        b.store(MemTy::I32, l(s), 8, l(end));
        b.ret(vec![]);
        out.push(b.finish());

        // rewind(n): the last n frames pushed (innermost first) are the next to
        // resume (outermost first), before the frames still to resume.
        let mut b = FnBuilder::new(task_rt::REWIND, vec![ValTy::I32], vec![]);
        let s = st(&mut b, state);
        let pushed = b.load(MemTy::I32, l(s), 16);
        let n = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
        let over = b.bin32(BinOp::GtS, l(n), l(pushed));
        b.if_(l(over), |b| b.assign(n, Expr::Op(l(pushed))));
        let depth = b.load(MemTy::I32, l(s), 8);
        let count = b.load(MemTy::I32, l(s), 4);
        let rest = b.bin32(BinOp::Sub, l(count), l(depth));
        let rest = b.set(ValTy::I32, Expr::Op(l(rest)));
        let neg = b.bin32(BinOp::LtS, l(rest), i32c(0));
        b.if_(l(neg), |b| b.assign(rest, Expr::Op(i32c(0))));
        let total = b.bin32(BinOp::Add, l(n), l(rest));
        let bytes = b.bin32(BinOp::Mul, l(total), i32c(FRAME));
        let bytes = b.bin32(BinOp::Add, l(bytes), i32c(8));
        let fresh = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(bytes), i32c(8)],
            &[ValTy::I32],
        )[0];
        let pbase = b.load(MemTy::I32, l(s), 12);
        let base = b.load(MemTy::I32, l(s), 0);
        // The rewound frames, outermost (the last pushed) first.
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(k), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let from = b.bin32(BinOp::Sub, l(pushed), i32c(1));
            let from = b.bin32(BinOp::Sub, l(from), l(k));
            let off = b.bin32(BinOp::Mul, l(from), i32c(FRAME));
            let src = b.bin32(BinOp::Add, l(pbase), l(off));
            let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
            let dst = b.bin32(BinOp::Add, l(fresh), l(off));
            b.emit(Inst::Copy {
                dst: l(dst),
                src: l(src),
                len: i32c(FRAME),
            });
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            b.emit(Inst::Br(0));
        });
        // Then the frames still to resume, as they were.
        let off = b.bin32(BinOp::Mul, l(depth), i32c(FRAME));
        let src = b.bin32(BinOp::Add, l(base), l(off));
        let off = b.bin32(BinOp::Mul, l(n), i32c(FRAME));
        let dst = b.bin32(BinOp::Add, l(fresh), l(off));
        let len = b.bin32(BinOp::Mul, l(rest), i32c(FRAME));
        b.emit(Inst::Copy {
            dst: l(dst),
            src: l(src),
            len: l(len),
        });
        b.store(MemTy::I32, l(s), 0, l(fresh));
        b.store(MemTy::I32, l(s), 4, l(total));
        b.store(MemTy::I32, l(s), 8, i32c(0));
        let left = b.bin32(BinOp::Sub, l(pushed), l(n));
        b.store(MemTy::I32, l(s), 16, l(left));
        b.ret(vec![]);
        out.push(b.finish());
        out
    }
}
