//! A world for lowered Patina code with no backend: one entity carrying every
//! unit of the mod, the task runtime a function that waits calls
//! (`patina.task.*`), and a task system that resumes paused calls the way
//! the core task runtime does (`patina_link::tasks`): a task's frames are handed over outermost
//! first, the function is called in mode 1 with zeroed arguments, the frames it pushes
//! (innermost first) become the task's new stack, and status 1 means it paused again.
//!
//! Everything code asks of the outside is written to [`Stub::log`] in order, so a
//! test can assert what ran and when.

use std::collections::{BTreeMap, HashMap};

use patina_host::BindingId;
use patina_ir::frame::{SLOT, Stored, stored};
use patina_ir::lower::{self, flat, none_of, task_rt};
use patina_ir::suspend;
use patina_ir::{Callee, Inst, MemTy, Operand, ValTy};
use patina_sema::{Const, Ty};

use crate::front::Compiled;
use crate::{Host, Machine, Memory, Reply, Trap, Val};

/// One frame of a paused call.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameRec {
    pub function: u32,
    pub site: u32,
    pub layout: u64,
    pub bytes: Vec<u8>,
}

/// Something code asked of the outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// `host:Player.tell`, `emit:Door.opened`, `patina.predicted.server_end`,
    /// `patina.has.Counter`, `patina.remote.Counter.bump`, `run_begin`, `run_end`.
    pub name: String,
    pub args: Vec<Val>,
}

/// A started task.
#[derive(Clone, Debug)]
pub struct Task {
    pub id: i64,
    /// Outermost first.
    pub stack: Vec<FrameRec>,
    /// The tick it is due, or -1.
    pub wake_at: i64,
    pub every: bool,
    pub cancelled: bool,
    /// It has not run since it was started.
    pub fresh: bool,
    /// What it waits for of events, and the event that woke it.
    pub events: crate::waits::TaskEvents,
}

/// A host function a test scripts: the binding's name (`Player.tell`), its
/// arguments and the memory; `None` leaves the default (zeros).
pub type HostHook = Box<dyn FnMut(&str, &[Val], &mut Memory) -> Option<Vec<Val>>>;

/// Says whether the host refuses a call of one of its members ([`Stub::refusals`]):
/// the member's name and values, then the host's reason when it refuses, none when
/// it lets the call go to [`Stub::hook`].
pub type RefusalHook = Box<dyn FnMut(&str, &[Val], &mut Memory) -> Option<String>>;

/// Answers an op on a conserved value in place of the world's own cells
/// ([`Stub::ledger`]): the op, its values (as [`patina_ir::Inst::Conserved`] lists
/// them) and the memory its text is in; what it gives, or its trap.
pub type LedgerHook =
    Box<dyn FnMut(&patina_ir::ConservedOp, &[Val], &Memory) -> Result<Vec<Val>, Trap>>;

/// Whether the entity with a handle carries a unit of the mod, by its name.
pub type HasHook = Box<dyn FnMut(&str, i64) -> bool>;

/// The player whose body the entity with a handle is: their peer and id
/// (the profile's narrowing entry, `types.narrow`), by the handle.
pub type PlayersHook = Box<dyn FnMut(i64) -> Option<(i64, i64, i64)>>;

/// The unit a run is about, in a test [B2]: values by name the host's own ops read
/// and write through the test's [`Stub::ops`] (Manifold's block properties), and
/// the draws `random(in:)` gives, in order (none: each draw is its range's low
/// end) [T4].
#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub props: BTreeMap<String, i64>,
    pub draws: std::collections::VecDeque<i64>,
}

/// Conserved values as a host keeps them [O7]: what each cell of the one
/// entity holds, by its path (`balance`, `listings/7`), and what runs hold, by
/// handle (from 1). A run is balanced when it ends holding nothing.
#[derive(Clone, Debug, Default)]
pub struct ConservedCells {
    pub cells: BTreeMap<String, i64>,
    pub held: Vec<Option<i64>>,
}

impl ConservedCells {
    /// A value a run holds now: its handle.
    pub fn hold(&mut self, v: i64) -> i32 {
        self.held.push(Some(v));
        self.held.len() as i32
    }

    fn value(&self, h: Val) -> Result<i64, Trap> {
        let i = (h.i32() as usize).wrapping_sub(1);
        self.held
            .get(i)
            .copied()
            .flatten()
            .ok_or_else(|| Trap::Host(format!("held value {} is spent", h.i32())))
    }

    fn spend(&mut self, h: Val) -> Result<i64, Trap> {
        let v = self.value(h)?;
        self.held[(h.i32() as usize) - 1] = None;
        Ok(v)
    }

    /// How many values runs hold: none when every run handed on what it took.
    pub fn holding(&self) -> usize {
        self.held.iter().flatten().count()
    }
}

/// A call of a function the module doesn't define and the stub doesn't know
/// ([`Stub::calls`]): its name, its arguments, the memory and the heap's next free
/// byte ([`alloc`] takes from it). `None` leaves it to the stub, which refuses it;
/// else the call's results, or its trap.
pub type CallHook<'h> =
    Box<dyn FnMut(&str, &[Val], &mut Memory, &mut u32) -> Option<Result<Vec<Val>, Trap>> + 'h>;

/// The host of a [`World`]. `'h` is what its [`Stub::calls`] hook may borrow.
pub struct Stub<'h> {
    pub log: Vec<Event>,
    /// The world's tick and its rate.
    pub now: i64,
    pub rate: i64,
    /// The next free byte of the heap (a bump allocator; nothing is freed).
    pub heap: u32,
    /// The frame table and each unit's frame (address, size).
    pub ctx: u32,
    pub frames: Vec<(u32, u32)>,
    saved: Vec<Vec<Vec<u8>>>,
    // The task being resumed.
    frames_in: Vec<FrameRec>,
    cursor: usize,
    frames_out: Vec<FrameRec>,
    pub cancelling: bool,
    wake: (i64, i32),
    /// Tasks `start` made that the world has not taken yet.
    pub spawned: Vec<Task>,
    /// How many of [`Stub::spawned`] there were at each open nested run's begin: a
    /// task started inside a call that can fail joins its transaction, and is
    /// dropped when it fails (`docs/decisions.md`, Failure).
    start_marks: Vec<usize>,
    /// The keys of the events the pause being built waits for.
    pub(crate) waiting: Vec<i64>,
    /// The event the task being resumed was woken by: its key, and where its bytes
    /// are and how many, until its wait takes it.
    pub(crate) woke: Option<(i64, u32, u32)>,
    pub(crate) next_task: i64,
    /// Whether this machine is the authority: a context block of the host's runs
    /// (Manifold's `server { }`).
    pub authority: bool,
    /// The entries lowering calls around the host's context blocks
    /// (`patina_host::surface::ContextEntries`), from the prelude's profile.
    contexts: Vec<patina_host::surface::ContextEntries>,
    /// The profile's entry that narrows a carrier ([`Stub::players`] answers it).
    narrow: Option<String>,
    /// Whether the entity with this handle carries the unit.
    pub has: HasHook,
    /// The player whose body the entity with this handle is: their peer and id
    /// (the profile's `types.narrow`); none by default.
    pub players: PlayersHook,
    /// The handle of another entity a paused call kept, by its lasting id; `None`
    /// (and no hook) is an entity that is gone.
    pub again: Option<Box<dyn FnMut(i64) -> Option<i64>>>,
    pub hook: Option<HostHook>,
    /// Asked before [`Stub::hook`]: a host that may refuse a call of a member
    /// (`"refuses": true`) says so here, and the run faults at the call's line with
    /// what was refused and the host's reason, as the generic backend's glue reads a
    /// refusal. None by default: no call is refused.
    pub refusals: Option<RefusalHook>,
    pub conserved: ConservedCells,
    /// Answers the ops on conserved values instead of [`Stub::conserved`]: how a
    /// host built on this world keeps them in its own ledger, with its own undo (the
    /// nested runs' marks reach it through [`Stub::hook`]). None by default.
    pub ledger: Option<LedgerHook>,
    /// The unit a run's code is about: its values and draws [B2, T4].
    pub cell: Cell,
    /// Answers the host's own ops ([`patina_ir::host_ops`]) beside `random(in:)`,
    /// on the test's [`Cell`]: none answers none.
    pub ops: Option<OpHook>,
    bindings: HashMap<BindingId, String>,
    /// The lines `print` wrote, each with its level (0 info, 1 warn, 2 error).
    pub printed: Vec<(u8, String)>,
    /// Told each line `print` writes as it is written, with its level: how a host
    /// built on this world keeps the lines in order with what its own members
    /// write ([`Stub::hook`]). None by default.
    pub on_print: Option<PrintHook>,
    /// Answers a call of a function no one else does: how a host built on this world
    /// gives a module what its own backend's link would (a call into another mod,
    /// through the host). None by default.
    pub calls: Option<CallHook<'h>>,
    /// The handle of the one carrier this world's runs are about, which is also its
    /// lasting id: what a host of many carriers sets, one world for each, as a
    /// generic host's handle is its lasting id. None for [`HANDLE`] and [`ENTITY_ID`].
    /// With it, a wait on another carrier's event waits for that carrier's signal
    /// ([`patina_ir::carrier_event_key`]), as the generic backend's does.
    pub carrier: Option<i64>,
    /// Whether the host sends a carrier's gone notice (`guest.instances.gone`): a
    /// wait on another carrier's event also waits for it
    /// ([`patina_ir::carrier_gone_key`]), and the resume it makes finds that carrier
    /// gone, as the generic backend's does. False by default.
    pub gone: bool,
    /// The keys of the dependencies' events this world's code waits for: a wait for
    /// one waits for the signal the raising mod's run sends on the carrier it is
    /// about ([`patina_ir::carrier_event_key`]: the entity named, else this world's
    /// carrier, 0 on a host of singletons), as the generic backend's does. Empty
    /// by default.
    pub mod_waits: std::collections::BTreeSet<i64>,
}

impl Stub<'_> {
    /// The handle and the lasting id every run is about.
    pub fn me(&self) -> (i64, i64) {
        self.carrier.map_or((HANDLE, ENTITY_ID), |h| (h, h))
    }

    /// The key a pause waits on for event `key` about the entity of lasting id `on`:
    /// that carrier's signal, when this world is one carrier of many and `on` is
    /// another; else none, and the event's own.
    /// A wait for a dependency's event ([`Stub::mod_waits`]) always waits for a
    /// signal, on the carrier it is about.
    fn carrier_key(&self, on: i64, key: i64) -> Option<i64> {
        if self.mod_waits.contains(&(key & i64::MAX)) {
            let own = self.carrier.unwrap_or(0);
            let about = if on == 0 || self.carrier.is_none() {
                own
            } else {
                on
            };
            return Some(patina_ir::carrier_event_key(about, key));
        }
        let h = self.carrier?;
        (on != 0 && on != h).then(|| patina_ir::carrier_event_key(on, key))
    }
}

/// A host's op a test answers ([`Stub::ops`]): the op, its values, the types of
/// what it gives and the test's cell; `None` for an op it doesn't know.
pub type OpHook =
    Box<dyn FnMut(&patina_ir::HostOp, &[Val], &[ValTy], &mut Cell) -> Option<Vec<Val>>>;

/// Told each line `print` writes, with its level ([`Stub::on_print`]).
pub type PrintHook = Box<dyn FnMut(u8, &str)>;

/// `size` bytes of `mem`'s heap, aligned to `align`, `heap` its next free byte: what a
/// [`CallHook`] puts a value it hands the module in.
pub fn alloc(heap: &mut u32, mem: &mut Memory, size: u32, align: u32) -> u32 {
    let a = align.max(1);
    let p = (*heap + a - 1) & !(a - 1);
    *heap = p + size;
    mem.ensure(*heap + 8);
    p
}

impl Stub<'_> {
    /// `size` bytes of the heap, aligned to `align`.
    pub(crate) fn alloc(&mut self, mem: &mut Memory, size: u32, align: u32) -> u32 {
        alloc(&mut self.heap, mem, size, align)
    }

    /// `bytes` put on the heap: where they are. How a host hands the module a
    /// value's bytes.
    pub fn alloc_bytes(&mut self, mem: &mut Memory, bytes: &[u8]) -> u32 {
        let p = alloc(&mut self.heap, mem, (bytes.len() as u32).max(1), 8);
        mem.write(p, bytes).expect("room the heap just gave");
        p
    }

    fn event(&mut self, name: impl Into<String>, args: &[Val]) {
        self.log.push(Event {
            name: name.into(),
            args: args.to_vec(),
        });
    }

    fn snapshot(&self, mem: &Memory) -> Result<Vec<Vec<u8>>, Trap> {
        self.frames
            .iter()
            .map(|(at, size)| mem.read(*at, *size).map(<[u8]>::to_vec))
            .collect()
    }
}

fn zeros(results: &[ValTy]) -> Vec<Val> {
    results.iter().map(|t| Val::zero(*t)).collect()
}

impl Host for Stub<'_> {
    fn heap_top(&self) -> Option<u32> {
        Some(self.heap)
    }

    fn call(
        &mut self,
        mem: &mut Memory,
        callee: &Callee,
        args: &[Val],
        _results: &[ValTy],
    ) -> Result<Reply, Trap> {
        let Callee::Func(name) = callee else {
            return Err(Trap::Host(format!("no stub for {callee:?}")));
        };
        let vals = |v: Vec<Val>| Ok(Reply::Values(v));
        match name.as_str() {
            patina_ir::runtime::ALLOC => {
                let p = alloc(
                    &mut self.heap,
                    mem,
                    args[0].i32() as u32,
                    args[1].i32() as u32,
                );
                vals(vec![Val::I32(p as i32)])
            }
            "patina.pc.varint_write" => {
                let mut p = args[0].i32() as u32;
                let mut v = args[1].i64() as u64;
                loop {
                    let byte = (v & 0x7f) as u8;
                    v >>= 7;
                    mem.write(p, &[if v == 0 { byte } else { byte | 0x80 }])?;
                    p += 1;
                    if v == 0 {
                        break;
                    }
                }
                vals(vec![Val::I32(p as i32)])
            }
            "patina.pc.varint_read" => {
                let mut p = args[0].i32() as u32;
                let (mut v, mut shift) = (0u64, 0u32);
                loop {
                    let byte = mem.read(p, 1)?[0];
                    p += 1;
                    v |= u64::from(byte & 0x7f) << shift;
                    shift += 7;
                    if byte & 0x80 == 0 || shift >= 64 {
                        break;
                    }
                }
                vals(vec![Val::I64(v as i64), Val::I32(p as i32)])
            }
            task_rt::NEXT_FRAME => {
                let Some(f) = self.frames_in.get(self.cursor).cloned() else {
                    return vals(vec![Val::I32(0), Val::I32(0)]);
                };
                self.cursor += 1;
                let p = alloc(&mut self.heap, mem, f.bytes.len() as u32 + 8, 8);
                mem.write(p, &f.bytes)?;
                vals(vec![Val::I32(f.site as i32), Val::I32(p as i32)])
            }
            task_rt::PUSH_FRAME => {
                // The call that would make one frame past the most fails the run, as
                // the backend's task runtime fails it.
                if self.frames_out.len() >= task_rt::MAX_FRAMES as usize {
                    return Err(Trap::Fault {
                        reason: format!(
                            "calls that wait are nested too deep (at most {})",
                            task_rt::MAX_FRAMES
                        ),
                        file: 0,
                        line: 0,
                    });
                }
                let bytes = mem
                    .read(args[3].i32() as u32, args[4].i32() as u32)?
                    .to_vec();
                self.frames_out.push(FrameRec {
                    function: args[0].i32() as u32,
                    site: args[1].i32() as u32,
                    layout: args[2].i64() as u64,
                    bytes,
                });
                vals(vec![])
            }
            task_rt::CANCELLING => vals(vec![Val::I32(i32::from(self.cancelling))]),
            task_rt::SET_CANCELLING => {
                self.cancelling = args[0].i32() != 0;
                vals(vec![])
            }
            task_rt::NOW => vals(vec![Val::I64(self.now)]),
            task_rt::TICKS => {
                // Rounded at the world's rate, at least 0 (`tasks.rs`).
                let t = (args[0].f64() * self.rate as f64 + 0.5) as i64;
                vals(vec![Val::I64(t.max(0))])
            }
            task_rt::WAKE_GET => vals(vec![Val::I64(self.wake.0), Val::I32(self.wake.1)]),
            task_rt::WAKE_SET => {
                self.wake = (args[0].i64(), args[1].i32());
                vals(vec![])
            }
            // The one entity here is found again by its lasting id; any other id
            // is of something gone.
            task_rt::AGAIN => {
                let id = args[0].i64();
                let (me, my_id) = self.me();
                let gone_now = self.carrier.is_some()
                    && self.gone
                    && matches!(self.woke, Some((k, ..)) if k == patina_ir::carrier_gone_key(id));
                let handle = match id {
                    0 => 0,
                    _ if gone_now => task_rt::GONE,
                    id if id == my_id => me,
                    other => match self.again.as_mut().and_then(|f| f(other)) {
                        Some(h) => h,
                        None => task_rt::GONE,
                    },
                };
                vals(vec![Val::I64(handle)])
            }
            // The one player here, as they were handed to the handler; anyone else
            // has left.
            task_rt::NARROWED_AGAIN => {
                if [args[0], args[1]] == [PLAYER[1], PLAYER[2]] {
                    vals(vec![PLAYER[0], PLAYER[3], PLAYER[4]])
                } else {
                    vals(vec![Val::I64(0), Val::I64(task_rt::GONE), Val::I64(0)])
                }
            }
            task_rt::ON_EVENT => {
                match self.carrier_key(args[0].i64(), args[1].i64()) {
                    Some(k) => self.on_signal(k)?,
                    None => self.on_event(args[1].i64())?,
                }
                vals(vec![])
            }
            task_rt::TAKE_EVENT => vals(match self.carrier_key(args[1].i64(), args[0].i64()) {
                Some(k) => self.take_signal(k),
                None => self.take_event(args[0].i64()),
            }),
            // The run in progress, on the one carrier this world is about.
            patina_ir::RUN_HANDLE => vals(vec![Val::I64(self.me().0)]),
            patina_ir::RUN_CTX => vals(vec![Val::I32(self.ctx as i32)]),
            // A carrier's handle is its lasting id; one gone isn't listed here.
            task_rt::GONE_ON if self.carrier.is_some() => {
                if self.gone {
                    self.on_signal(patina_ir::carrier_gone_key(args[0].i64()))?;
                }
                vals(vec![])
            }
            task_rt::ON_SIGNAL => {
                self.on_signal(args[0].i64())?;
                vals(vec![])
            }
            task_rt::TAKE_SIGNAL => vals(self.take_signal(args[0].i64())),
            task_rt::EVENTS_CLEAR => {
                self.waiting.clear();
                vals(vec![])
            }
            task_rt::KEEP_INNER => {
                for i in (self.cursor..self.frames_in.len()).rev() {
                    let f = self.frames_in[i].clone();
                    self.frames_out.push(f);
                }
                vals(vec![])
            }
            task_rt::PUSHED => vals(vec![Val::I32(self.frames_out.len() as i32)]),
            task_rt::KEEP_NEXT => {
                let n = args[0].i32().max(0) as usize;
                let end = (self.cursor + n).min(self.frames_in.len());
                for i in (self.cursor..end).rev() {
                    let f = self.frames_in[i].clone();
                    self.frames_out.push(f);
                }
                self.cursor = end;
                vals(vec![])
            }
            task_rt::REWIND => {
                let n = (args[0].i32().max(0) as usize).min(self.frames_out.len());
                let mut top = self.frames_out.split_off(self.frames_out.len() - n);
                top.reverse();
                top.extend(
                    self.frames_in
                        .drain(self.cursor.min(self.frames_in.len())..),
                );
                self.frames_in = top;
                self.cursor = 0;
                vals(vec![])
            }
            lower::START_TASK => {
                let bytes = mem
                    .read(args[5].i32() as u32, args[6].i32() as u32)?
                    .to_vec();
                self.next_task += 1;
                let id = self.next_task;
                self.spawned.push(Task {
                    id,
                    stack: vec![FrameRec {
                        function: args[2].i32() as u32,
                        site: args[3].i32() as u32,
                        layout: args[4].i64() as u64,
                        bytes,
                    }],
                    wake_at: -1,
                    every: false,
                    cancelled: false,
                    fresh: true,
                    events: Default::default(),
                });
                self.event(name.clone(), &args[..5]);
                vals(vec![Val::I64(id)])
            }
            // One entity, one set of frames: a call on "another" entity already
            // works on them.
            patina_ir::FLUSH_FRAMES | patina_ir::RELOAD_FRAMES => vals(vec![]),
            // A call's guard: this world keeps the old rule, the frames always go.
            n if n.starts_with("patina.guard.") => vals(vec![Val::I32(1)]),
            patina_ir::SAVE_FRAMES => {
                let snap = self.snapshot(mem)?;
                self.saved.push(snap);
                vals(vec![Val::I32(self.saved.len() as i32 - 1)])
            }
            patina_ir::RESTORE_FRAMES => {
                let snap = self.saved[args[1].i32() as usize].clone();
                for ((at, _), bytes) in self.frames.clone().into_iter().zip(snap) {
                    mem.write(at, &bytes)?;
                }
                vals(vec![])
            }
            // A context block of the host's opens (Manifold's `server { }`): it runs
            // on the authority, which this world is unless a test says otherwise.
            n if self.contexts.iter().any(|c| c.begin == n) => {
                self.event(name.clone(), args);
                vals(vec![Val::I32(i32::from(self.authority))])
            }
            n if n == lower::UPGRADE_MARK || self.contexts.iter().any(|c| c.end == n) => {
                self.event(name.clone(), args);
                vals(vec![])
            }
            // `print(…)`: the line, at its level; text for each reader as its
            // message's bytes.
            n if n.starts_with(patina_ir::PRINT) || n.starts_with(patina_ir::PRINT_TEXT) => {
                let level = n
                    .rsplit('.')
                    .next()
                    .and_then(|l| l.parse().ok())
                    .unwrap_or(0);
                let text = mem.read(args[0].i32() as u32, args[1].i32() as u32)?;
                let line = String::from_utf8_lossy(text).into_owned();
                if let Some(tell) = self.on_print.as_mut() {
                    tell(level, &line);
                }
                self.printed.push((level, line));
                vals(vec![])
            }
            n if self.narrow.as_deref() == Some(n) => {
                self.event(name.clone(), args);
                match (self.players)(args[0].i64()) {
                    Some((a, b, c)) => {
                        vals(vec![Val::I32(1), Val::I64(a), Val::I64(b), Val::I64(c)])
                    }
                    None => vals(vec![Val::I32(0), Val::I64(0), Val::I64(0), Val::I64(0)]),
                }
            }
            // A backend's own code failing the run in words (`patina_link`'s
            // `FAIL_HERE`), at the statement in progress.
            "patina.host.fail_here" => {
                let why = mem.read(args[0].i32() as u32, args[1].i32() as u32)?;
                Err(Trap::Fault {
                    reason: String::from_utf8_lossy(why).into_owned(),
                    file: 0,
                    line: 0,
                })
            }
            n if n.starts_with("patina.has.") => {
                self.event(n, args);
                let yes = (self.has)(&n["patina.has.".len()..], args[0].i64());
                vals(vec![Val::I32(i32::from(yes))])
            }
            n if n.starts_with("patina.remote.") => {
                // One entity carries everything here: the call runs on it.
                self.event(n, args);
                let mut a = vec![Val::I32(self.ctx as i32)];
                a.extend_from_slice(args);
                Ok(Reply::Call(n["patina.remote.".len()..].to_string(), a))
            }
            other => {
                let heap = &mut self.heap;
                match self.calls.as_mut().and_then(|f| f(other, args, mem, heap)) {
                    Some(r) => r.map(Reply::Values),
                    None => Err(Trap::Host(format!("no stub for `{other}`"))),
                }
            }
        }
    }

    fn inst(
        &mut self,
        mem: &mut Memory,
        inst: &Inst,
        args: &[Val],
        results: &[ValTy],
    ) -> Result<Vec<Val>, Trap> {
        match inst {
            Inst::HostCall { binding, .. } => {
                let name = self
                    .bindings
                    .get(binding)
                    .cloned()
                    .unwrap_or_else(|| format!("{binding:?}"));
                self.event(format!("host:{name}"), args);
                if let Some(why) = self.refusals.as_mut().and_then(|r| r(&name, args, mem)) {
                    // At the statement in progress: the machine places it.
                    return Err(Trap::Fault {
                        reason: format!("{}{why}", patina_ir::refused_words(&name)),
                        file: 0,
                        line: 0,
                    });
                }
                let scripted = self.hook.as_mut().and_then(|h| h(&name, args, mem));
                Ok(scripted.unwrap_or_else(|| zeros(results)))
            }
            Inst::Emit { unit, event, .. } => {
                self.event(format!("emit:{unit}.{event}"), args);
                Ok(vec![])
            }
            Inst::Conserved { op, .. } if self.ledger.is_some() => {
                self.event(format!("conserved:{op:?}"), args);
                let answer = self.ledger.as_mut().expect("the arm's guard");
                answer(op, args, mem)
            }
            Inst::Conserved { op, .. } => self.conserved(mem, op, args),
            Inst::HostOp { op, .. } => self.host_op(op, args, results),
            // A nested run's marks: a scripted host that keeps state of its own
            // hears them too, so a failed run undoes what it did there [A2].
            Inst::RunBegin => {
                self.start_marks.push(self.spawned.len());
                self.event("run_begin", args);
                if let Some(h) = self.hook.as_mut() {
                    h("run_begin", args, mem);
                }
                Ok(vec![])
            }
            Inst::RunEnd { .. } => {
                let mark = self.start_marks.pop().unwrap_or(0);
                if args.first().is_some_and(|ok| ok.i32() == 0) {
                    self.spawned.truncate(mark);
                }
                self.event("run_end", args);
                if let Some(h) = self.hook.as_mut() {
                    h("run_end", args, mem);
                }
                Ok(vec![])
            }
            other => Err(Trap::Host(format!("no stub for {other:?}"))),
        }
    }
}

impl Stub<'_> {
    /// An op of the host's own ([`patina_ir::host_ops`]): the draws of the test's
    /// unit [T4], and what the test's [`Stub::ops`] answers [B2]. Logged as
    /// `op:<name> <fixed values>`.
    fn host_op(
        &mut self,
        op: &patina_ir::HostOp,
        args: &[Val],
        results: &[ValTy],
    ) -> Result<Vec<Val>, Trap> {
        use patina_ir::host_ops as H;
        self.event(format!("op:{} {:?}", op.name, op.imm), args);
        if let Some(answer) = self
            .ops
            .as_mut()
            .and_then(|h| h(op, args, results, &mut self.cell))
        {
            return Ok(answer);
        }
        Ok(match op.name.as_str() {
            H::RANDOM => {
                let (lo, hi) = (args[0].i64(), args[1].i64());
                let v = self.cell.draws.pop_front().unwrap_or(lo);
                if v < lo || v > hi {
                    return Err(Trap::Host(format!(
                        "the test's draw {v} is outside {lo}..{hi}"
                    )));
                }
                vec![Val::I64(v)]
            }
            other => return Err(Trap::Host(format!("no stub for the host op `{other}`"))),
        })
    }

    /// An op on a conserved value, on the one entity's cells [O7]. A status is -1,
    /// or the case of the prelude's error (`not_enough` 0).
    fn conserved(
        &mut self,
        mem: &mut Memory,
        op: &patina_ir::ConservedOp,
        args: &[Val],
    ) -> Result<Vec<Val>, Trap> {
        use patina_ir::ConservedOp as A;
        self.event(format!("conserved:{op:?}"), args);
        let path = |p: Val, n: Val| -> Result<String, Trap> {
            Ok(String::from_utf8_lossy(mem.read(p.i32() as u32, n.i32() as u32)?).into_owned())
        };
        let a = &mut self.conserved;
        let taken = |a: &mut ConservedCells, cell: String, count: i64| {
            let have = a.cells.get(&cell).copied().unwrap_or(0);
            if count < 0 || count > have {
                return vec![Val::I32(0), Val::I32(0)];
            }
            if count == have {
                a.cells.remove(&cell);
            } else {
                a.cells.insert(cell, have - count);
            }
            vec![Val::I32(-1), Val::I32(a.hold(count))]
        };
        Ok(match op {
            A::Mint { .. } => vec![Val::I32(a.hold(args[0].i64()))],
            A::Take { var, .. } => taken(a, var.clone(), args[1].i64()),
            A::TakeAt { .. } => {
                let cell = path(args[1], args[2])?;
                taken(a, cell, args[3].i64())
            }
            A::Put { var, .. } => {
                let v = a.spend(args[1])?;
                *a.cells.entry(var.clone()).or_default() += v;
                vec![]
            }
            A::PutAt { .. } => {
                let cell = path(args[1], args[2])?;
                let v = a.spend(args[3])?;
                *a.cells.entry(cell).or_default() += v;
                vec![]
            }
            A::ValueOf { var, .. } => vec![Val::I64(a.cells.get(var).copied().unwrap_or(0))],
            A::ValueOfAt { .. } => {
                let cell = path(args[1], args[2])?;
                vec![Val::I64(a.cells.get(&cell).copied().unwrap_or(0))]
            }
            A::Split => {
                let v = a.value(args[0])?;
                let n = args[1].i64();
                if n < 0 || n > v {
                    vec![Val::I32(0), Val::I32(0)]
                } else {
                    a.held[(args[0].i32() as usize) - 1] = Some(v - n);
                    vec![Val::I32(-1), Val::I32(a.hold(n))]
                }
            }
            A::Merge => {
                let other = a.spend(args[1])?;
                let into = a.value(args[0])?;
                a.held[(args[0].i32() as usize) - 1] = Some(into + other);
                vec![]
            }
            A::Burn => {
                a.spend(args[0])?;
                vec![]
            }
            A::HeldValue => vec![Val::I64(a.value(args[0])?)],
        })
    }
}

/// The entity every run in a [`World`] is about.
pub const HANDLE: i64 = 77;
pub const ENTITY_ID: i64 = 4242;

/// A player, as a handler's `Player` parameter is passed: its peer, its durable id
/// (high, low), and its body's handle and durable id.
pub const PLAYER: [Val; 5] = [
    Val::I64(9),
    Val::I64(0),
    Val::I64(31),
    Val::I64(88),
    Val::I64(5151),
];

/// How a resumed task's call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resumed {
    /// It returned (status 0) and the task is gone.
    Finished,
    /// It paused again.
    Paused,
    /// It was cancelled and unwound (status 2); the task is gone.
    Cancelled,
}

pub struct World<'m> {
    pub m: Machine<'m, Stub<'m>>,
    pub mod_: &'m Compiled,
    pub tasks: Vec<Task>,
    /// What the world was told is wrong, as the engine's problems say it.
    pub problems: Vec<String>,
}

impl<'m> World<'m> {
    /// A world with one entity carrying every unit, each var and setting at
    /// its starting value. Ticks are 20 a second.
    pub fn new(c: &'m Compiled) -> World<'m> {
        let mut bindings = HashMap::new();
        for m in c.prelude.all_members() {
            // A global (`host let`) by its own name; a member after its receiver's.
            let name = match m.receiver {
                Ty::Unit => m.name.clone(),
                r => format!("{}.{}", c.prelude_type_name(r), m.name),
            };
            bindings.insert(m.id, name);
        }
        let stub = Stub {
            log: Vec::new(),
            now: 0,
            rate: 20,
            heap: 0,
            ctx: 0,
            frames: Vec::new(),
            saved: Vec::new(),
            frames_in: Vec::new(),
            cursor: 0,
            frames_out: Vec::new(),
            cancelling: false,
            wake: (-1, 0),
            spawned: Vec::new(),
            start_marks: Vec::new(),
            waiting: Vec::new(),
            woke: None,
            next_task: 0,
            authority: true,
            contexts: c
                .prelude
                .surface
                .contexts
                .values()
                .filter_map(|x| x.entries.clone())
                .collect(),
            narrow: c.prelude.surface.types.narrow.clone(),
            has: Box::new(|_, _| true),
            players: Box::new(|_| None),
            again: None,
            hook: None,
            refusals: None,
            ledger: None,
            conserved: ConservedCells::default(),
            cell: Cell::default(),
            ops: None,
            bindings,
            printed: Vec::new(),
            on_print: None,
            calls: None,
            carrier: None,
            gone: false,
            mod_waits: Default::default(),
        };
        let mut m = Machine::new(&c.module, stub);
        m.host.heap = m.heap_base();
        let ctx = alloc(
            &mut m.host.heap,
            &mut m.mem,
            (c.units.len() as u32 * 4).max(4),
            8,
        );
        m.host.ctx = ctx;
        let mut w = World {
            m,
            mod_: c,
            tasks: Vec::new(),
            problems: Vec::new(),
        };
        for (ci, comp) in c.units.iter().enumerate() {
            let layout = &c.layouts[ci];
            let size = layout.size.max(8);
            let at = alloc(&mut w.m.host.heap, &mut w.m.mem, size, 8);
            w.m.host.frames.push((at, size));
            w.m.mem
                .store(
                    MemTy::I32,
                    ctx + lower::ctx_offset(ci as u16),
                    Val::I32(at as i32),
                )
                .expect("the frame table");
            let inits = comp
                .vars
                .iter()
                .map(|v| (v.ty, &v.init))
                .chain(comp.settings.iter().map(|s| (s.ty, &s.init)));
            for (slot, (ty, init)) in layout.slots.iter().zip(inits) {
                let vals = w.const_vals(ty, init);
                w.store_slot(at + slot.offset, ty, &vals);
            }
        }
        w
    }

    fn const_vals(&mut self, ty: Ty, c: &Const) -> Vec<Val> {
        let op = |o: &Operand| match o {
            Operand::I32(n) => Val::I32(*n),
            Operand::I64(n) => Val::I64(*n),
            Operand::F64(b) => Val::F64(f64::from_bits(*b)),
            other => panic!("a constant operand {other:?}"),
        };
        let inner = ty.inner().unwrap_or(ty);
        let mut vals = match c {
            Const::None => return none_of(ty).iter().map(op).collect(),
            // An empty map: no entries, anywhere.
            Const::Empty => vec![Val::I32(0), Val::I32(0)],
            // A list setting's items: rows of their flat values, eight bytes each,
            // as a list's are [T3].
            Const::List(items) => {
                let item = ty.item().expect("a list's type");
                let stride = patina_ir::lower::list_stride(item);
                let size = (stride * items.len() as u32).max(8);
                let rows = alloc(&mut self.m.host.heap, &mut self.m.mem, size, 8);
                for (j, c) in items.iter().enumerate() {
                    let vals = self.const_vals(item, c);
                    for (k, v) in vals.iter().enumerate() {
                        let mt = match v {
                            Val::I32(_) => MemTy::I32,
                            Val::I64(_) => MemTy::I64,
                            _ => MemTy::F64,
                        };
                        let at = rows + j as u32 * stride + SLOT * k as u32;
                        self.m.mem.store(mt, at, *v).expect("a list's row");
                    }
                }
                vec![Val::I32(rows as i32), Val::I32(items.len() as i32)]
            }
            // A struct setting: each field's values in turn.
            // A place setting: its three axes [A2].
            Const::Struct(axes) if inner.is_float_vector() => axes
                .iter()
                .flat_map(|c| self.const_vals(Ty::Distance, c))
                .collect(),
            Const::Struct(fields) => {
                let Ty::Struct(st) = inner else {
                    panic!("a struct's type: {ty:?}")
                };
                let mut v = Vec::new();
                for (c, (_, t)) in fields.iter().zip(&st.fields) {
                    v.extend(self.const_vals(*t, c));
                }
                v
            }
            Const::Int(n) => vec![Val::I64(*n)],
            Const::Bool(b) => vec![Val::I32(i32::from(*b))],
            Const::Float(b) => vec![Val::F64(f64::from_bits(*b))],
            Const::Enum(_, case) => vec![Val::I32(i32::from(*case))],
            // Its case, then every case's values: its own as written, the others'
            // at zero [A3; Q45].
            Const::Case(case, values) => {
                let Ty::Payload(p) = inner else {
                    panic!("a case's type: {ty:?}")
                };
                let mut v = vec![Val::I32(i32::from(*case))];
                for (ci, (_, fields)) in p.cases.iter().enumerate() {
                    for (k, (_, t)) in fields.iter().enumerate() {
                        match values.get(k).filter(|_| ci == usize::from(*case)) {
                            Some(c) => v.extend(self.const_vals(*t, c)),
                            None => v.extend(flat(*t).into_iter().map(Val::zero)),
                        }
                    }
                }
                v
            }
            Const::Str(s) | Const::Asset(s) | Const::Part(s) => {
                let p = alloc(
                    &mut self.m.host.heap,
                    &mut self.m.mem,
                    s.len() as u32 + 1,
                    1,
                );
                self.m.mem.write(p, s.as_bytes()).expect("a string");
                vec![Val::I32(p as i32), Val::I32(s.len() as i32)]
            }
        };
        // A `T?` with no value it never takes says it is there first.
        if ty.inner().is_some() && !inner.has_niche() {
            vals.insert(0, Val::I32(1));
        }
        // Fewer values than the type is wide (a struct's zero start): pad.
        let want = flat(ty);
        while vals.len() < want.len() {
            vals.push(Val::zero(want[vals.len()]));
        }
        vals
    }

    fn store_slot(&mut self, at: u32, ty: Ty, vals: &[Val]) {
        let mem = &mut self.m.mem;
        let mt = |v: &Val| match v {
            Val::I32(_) => MemTy::I32,
            Val::I64(_) => MemTy::I64,
            _ => MemTy::F64,
        };
        match stored(ty) {
            Stored::Bytes => {
                for (k, v) in vals.iter().enumerate() {
                    mem.store(MemTy::I32, at + 4 * k as u32, *v)
                        .expect("a slot");
                }
            }
            Stored::Cells(_) => {
                for (k, v) in vals.iter().enumerate() {
                    mem.store(mt(v), at + SLOT * k as u32, *v).expect("a cell");
                }
            }
            _ => {
                if let Some(v) = vals.first() {
                    mem.store(mt(v), at, *v).expect("a slot");
                }
            }
        }
    }

    fn slot(&self, unit: &str, name: &str) -> (u32, Ty) {
        let ci = self.mod_.unit(unit);
        let comp = &self.mod_.units[ci];
        let layout = &self.mod_.layouts[ci];
        let i = comp
            .vars
            .iter()
            .position(|v| v.name == name)
            .or_else(|| {
                comp.settings
                    .iter()
                    .position(|s| s.name == name)
                    .map(|j| layout.vars + j)
            })
            .unwrap_or_else(|| panic!("`{unit}` has no `{name}`"));
        let s = layout.slots[i];
        (self.m.host.frames[ci].0 + s.offset, s.ty)
    }

    /// A var's or setting's flat values.
    pub fn var(&self, unit: &str, name: &str) -> Vec<Val> {
        let (at, ty) = self.slot(unit, name);
        let mem = &self.m.mem;
        let cell = |t: ValTy, at: u32| {
            let mt = match t {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            mem.load(mt, at).expect("a slot")
        };
        let tys = flat(ty);
        match stored(ty) {
            Stored::Bytes => (0..2).map(|k| cell(ValTy::I32, at + 4 * k)).collect(),
            Stored::Cells(_) => tys
                .iter()
                .enumerate()
                .map(|(k, t)| cell(*t, at + SLOT * k as u32))
                .collect(),
            _ => vec![cell(tys[0], at)],
        }
    }

    /// An int var.
    pub fn int(&self, unit: &str, name: &str) -> i64 {
        self.var(unit, name)[0].i64()
    }

    pub fn set_var(&mut self, unit: &str, name: &str, vals: &[Val]) {
        let (at, ty) = self.slot(unit, name);
        self.store_slot(at, ty, vals);
    }

    /// Call a handler or a function on the entity with its own arguments (flat). A
    /// function that waits is called fresh (mode 0) and gives its status first.
    pub fn call(&mut self, qualified: &str, args: &[Val]) -> Result<Vec<Val>, Trap> {
        let body = self.mod_.body(qualified);
        let mut a = vec![
            Val::I32(self.m.host.ctx as i32),
            Val::I64(self.m.host.me().0),
            Val::I64(self.m.host.me().1),
        ];
        a.extend_from_slice(args);
        if body.resumable {
            a.push(Val::I32(0));
        }
        let out = self.m.call(qualified, &a);
        let spawned: Vec<Task> = self.m.host.spawned.drain(..).collect();
        self.tasks.extend(spawned);
        out
    }

    /// Call a function that waits fresh, as a caller in a task would: when it pauses
    /// (status 1) the frames it pushed become a task, whose id this gives.
    pub fn start(&mut self, qualified: &str, args: &[Val]) -> Result<Option<i64>, Trap> {
        let h = &mut self.m.host;
        h.frames_in.clear();
        h.cursor = 0;
        h.frames_out.clear();
        h.cancelling = false;
        h.wake = (-1, 0);
        h.waiting.clear();
        h.woke = None;
        let out = self.call(qualified, args)?;
        if out.first() != Some(&Val::I32(1)) {
            return Ok(None);
        }
        let h = &mut self.m.host;
        h.next_task += 1;
        let id = h.next_task;
        let mut task = Task {
            id,
            stack: h.frames_out.drain(..).rev().collect(),
            wake_at: h.wake.0,
            every: h.wake.1 != 0,
            cancelled: false,
            fresh: false,
            events: Default::default(),
        };
        h.keep_events(&mut task);
        self.tasks.push(task);
        Ok(Some(id))
    }

    /// Resume task `id` now, as the task system does.
    pub fn resume(&mut self, id: i64) -> Result<Resumed, Trap> {
        let at = self
            .tasks
            .iter()
            .position(|t| t.id == id)
            .unwrap_or_else(|| panic!("no task {id}"));
        let mut task = self.tasks[at].clone();
        self.m.host.begin_events(&mut self.m.mem, &mut task)?;
        self.tasks[at].events.woke = None;
        let outer = task.stack.first().expect("a frame").function;
        let body = self
            .mod_
            .bodies
            .iter()
            .find(|b| b.resumable && suspend::function_id(&b.qualified) == outer)
            .unwrap_or_else(|| panic!("no function that waits has id {outer}"));
        let f = &body.lowered.function;
        let h = &mut self.m.host;
        h.frames_in = task.stack.clone();
        h.cursor = 0;
        h.frames_out.clear();
        h.cancelling = task.cancelled;
        h.wake = (-1, 0);
        let mut args = vec![
            Val::I32(h.ctx as i32),
            Val::I64(h.me().0),
            Val::I64(h.me().1),
        ];
        args.extend(
            f.params[3..f.params.len() - 1]
                .iter()
                .map(|t| Val::zero(*t)),
        );
        args.push(Val::I32(1));
        let out = self.m.call(&body.qualified, &args)?;
        let spawned: Vec<Task> = self.m.host.spawned.drain(..).collect();
        let status = out[0].i32();
        let h = &mut self.m.host;
        let result = match status {
            1 => {
                let t = &mut self.tasks[at];
                t.stack = h.frames_out.drain(..).rev().collect();
                t.wake_at = h.wake.0;
                t.every = h.wake.1 != 0;
                t.fresh = false;
                h.keep_events(t);
                Resumed::Paused
            }
            2 => {
                self.tasks.remove(at);
                Resumed::Cancelled
            }
            _ => {
                self.tasks.remove(at);
                Resumed::Finished
            }
        };
        self.tasks.extend(spawned);
        Ok(result)
    }

    /// Resume every task that is due at this tick, oldest first: one just started,
    /// one cancelled, one whose time has come, one that wakes every tick.
    pub fn run_due(&mut self) -> Result<(), Trap> {
        let now = self.m.host.now;
        let due: Vec<i64> = self
            .tasks
            .iter()
            .filter(|t| {
                t.fresh
                    || t.cancelled
                    || t.every
                    || t.events.woke.is_some()
                    || (t.wake_at >= 0 && now >= t.wake_at)
            })
            .map(|t| t.id)
            .collect();
        for id in due {
            if self.tasks.iter().any(|t| t.id == id) {
                self.resume(id)?;
            }
        }
        Ok(())
    }

    /// Move the clock on `ticks` ticks, running what is due at each (and at the
    /// tick it starts on).
    pub fn advance(&mut self, ticks: i64) -> Result<(), Trap> {
        self.run_due()?;
        for _ in 0..ticks {
            self.m.host.now += 1;
            self.run_due()?;
        }
        Ok(())
    }

    /// Run until no task is left, at most `limit` ticks: how many ticks it took.
    pub fn run(&mut self, limit: i64) -> Result<i64, Trap> {
        let start = self.m.host.now;
        self.run_due()?;
        while !self.tasks.is_empty() {
            if self.m.host.now - start >= limit {
                return Err(Trap::Host(format!(
                    "tasks still waiting after {limit} ticks"
                )));
            }
            self.m.host.now += 1;
            self.run_due()?;
        }
        Ok(self.m.host.now - start)
    }

    /// Cancel task `id`: it is resumed as cancelled at the next [`World::run_due`].
    pub fn cancel(&mut self, id: i64) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.cancelled = true;
        }
    }

    /// The log's entries whose name starts with `prefix`, as names.
    pub fn logged(&self, prefix: &str) -> Vec<String> {
        self.m
            .host
            .log
            .iter()
            .filter(|e| e.name.starts_with(prefix))
            .map(|e| e.name.clone())
            .collect()
    }

    /// A string in memory.
    pub fn text(&self, ptr: Val, len: Val) -> String {
        let bytes = self
            .m
            .mem
            .read(ptr.i32() as u32, len.i32() as u32)
            .expect("a string");
        String::from_utf8_lossy(bytes).into_owned()
    }
}

impl Compiled {
    /// A host member's receiver, as written in the prelude (`Player`, `Entity`).
    fn prelude_type_name(&self, ty: Ty) -> String {
        match ty {
            Ty::Host(h) => self.prelude.type_name(h.id),
            other => other.to_string(),
        }
    }
}

// ---- A brain's hooks [H2 to H5] ----------------------------------------------------

/// What a brain gives a hook: nothing, or an entity (the drop a score weighs, the
/// activity's target), by its handle and lasting id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    Nothing,
    Entity(i64, i64),
}

/// A target hook's answer, as the engine takes it (`HookTargetWire`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    None,
    Entity(i64),
    Position([f64; 3]),
}

/// A brain task after its start or a resume (the engine's `TaskPollWire`).
#[derive(Clone, Debug, PartialEq)]
pub enum TaskStep {
    /// Paused at a wait: the frames the engine keeps for it (outermost first) and
    /// the tick it wakes at.
    Running {
        frames: Vec<FrameRec>,
        wake: i64,
    },
    Done,
    /// `.failed(reason)`: the fail code, the case's number in `Fail`.
    Failed(u16),
}

impl World<'_> {
    /// What hook `qualified` is given: the entity, when the function takes one.
    fn given(&self, qualified: &str, given: Given) -> Vec<Val> {
        let takes = !self.mod_.body(qualified).typed.params.is_empty();
        match given {
            Given::Entity(h, id) if takes => vec![Val::I64(h), Val::I64(id)],
            _ => vec![],
        }
    }

    /// A score [H3]: its number, a whole one made a float.
    pub fn score(&mut self, qualified: &str, given: Given) -> Result<f64, Trap> {
        let args = self.given(qualified, given);
        let out = self.call(qualified, &args)?;
        Ok(match out[0] {
            Val::I64(n) => n as f64,
            v => v.f64(),
        })
    }

    pub fn condition(&mut self, qualified: &str, given: Given) -> Result<bool, Trap> {
        let args = self.given(qualified, given);
        Ok(self.call(qualified, &args)?[0].i32() != 0)
    }

    /// A target [H2]: a function's, or a setting's or `var`'s through the function
    /// the compiler makes for it (named as its member: `Magpie.nest`).
    pub fn target(&mut self, qualified: &str, given: Given) -> Result<Target, Trap> {
        let args = self.given(qualified, given);
        let ty = self.mod_.body(qualified).typed.ret;
        let out = self.call(qualified, &args)?;
        Ok(self.target_of(ty, &out))
    }

    fn target_of(&mut self, ty: Ty, v: &[Val]) -> Target {
        use patina_sema::Repr;
        match ty {
            Ty::Opt(t) if !t.has_niche() => {
                if v[0].i32() == 0 {
                    Target::None
                } else {
                    self.target_of(*t, &v[1..])
                }
            }
            Ty::Opt(t) => self.target_of(*t, v),
            // A player is their body.
            t if t.is_narrowed() => Target::Entity(v[3].i64()),
            t if t.is_float_vector() => Target::Position([v[0].f64(), v[1].f64(), v[2].f64()]),
            // A placed thing, by its lasting id: its entity now.
            Ty::Host(h) if h.repr == Repr::Placed => match v[0].i64() {
                0 => Target::None,
                ENTITY_ID => Target::Entity(HANDLE),
                id => match self.m.host.again.as_mut().and_then(|f| f(id)) {
                    Some(handle) => Target::Entity(handle),
                    None => Target::None,
                },
            },
            _ => match v[0].i64() {
                0 => Target::None,
                h => Target::Entity(h),
            },
        }
    }

    /// Start task `qualified` [H4]: it runs to its first wait, or to its end.
    pub fn task_start(&mut self, qualified: &str, given: Given) -> Result<TaskStep, Trap> {
        let h = &mut self.m.host;
        h.frames_in.clear();
        h.cursor = 0;
        h.frames_out.clear();
        h.cancelling = false;
        h.wake = (-1, 0);
        let args = self.given(qualified, given);
        let out = self.call(qualified, &args)?;
        self.task_answer(qualified, &out)
    }

    /// Resume a task paused at a wait with the frames it handed back, as the engine
    /// does at its wake. Asked before its wake, it answers that it is still waiting,
    /// with the same frames, and runs nothing.
    pub fn task_resume(
        &mut self,
        qualified: &str,
        frames: &[FrameRec],
        wake: i64,
    ) -> Result<TaskStep, Trap> {
        if self.m.host.now < wake {
            return Ok(TaskStep::Running {
                frames: frames.to_vec(),
                wake,
            });
        }
        if !self.frames_fit(qualified, frames) {
            return Ok(TaskStep::Failed(self.fail_code("other")));
        }
        let out = self.resume_frames(qualified, frames, false)?;
        self.task_answer(qualified, &out)
    }

    /// Stop a task at its wait [H5]: its `defer`s run, innermost first, and it
    /// makes no change but theirs. Whether it unwound (status 2): frames the code
    /// no longer has run nothing, their `defer`s included.
    pub fn task_stop(&mut self, qualified: &str, frames: &[FrameRec]) -> Result<bool, Trap> {
        if !self.frames_fit(qualified, frames) {
            return Ok(false);
        }
        let out = self.resume_frames(qualified, frames, true)?;
        Ok(out.first() == Some(&Val::I32(2)))
    }

    /// Whether every frame a task handed back is at a wait this code has, keeping
    /// what this code keeps there: its function, site and layout [M4]. The frames
    /// are the engine's while the task waits (E2), so code reloaded under it may not
    /// have them; then the task can't carry on, the problem says why, and its old
    /// code's `defer`s don't run (E17's limit).
    fn frames_fit(&mut self, qualified: &str, frames: &[FrameRec]) -> bool {
        let fits = |f: &FrameRec| {
            self.mod_.bodies.iter().any(|b| {
                b.lowered
                    .sites_wait
                    .iter()
                    .any(|w| (w.function, w.site, w.layout) == (f.function, f.site, f.layout))
            })
        };
        if frames.iter().all(fits) {
            return true;
        }
        self.problems.push(format!(
            "`{qualified}` was waiting when its code changed, at a wait the new code doesn't have as it was: it fails (`other`), and the brain chooses again; its `defer`s don't run"
        ));
        false
    }

    /// The `Fail` code of case `name` [H4].
    fn fail_code(&self, name: &str) -> u16 {
        self.mod_
            .prelude
            .enums
            .iter()
            .find(|e| e.name == "Fail")
            .and_then(|e| e.cases.iter().position(|c| c == name))
            .unwrap_or(0) as u16
    }

    fn resume_frames(
        &mut self,
        qualified: &str,
        frames: &[FrameRec],
        cancelling: bool,
    ) -> Result<Vec<Val>, Trap> {
        let f = &self.mod_.body(qualified).lowered.function;
        let h = &mut self.m.host;
        h.frames_in = frames.to_vec();
        h.cursor = 0;
        h.frames_out.clear();
        h.cancelling = cancelling;
        h.wake = (-1, 0);
        let mut args = vec![
            Val::I32(h.ctx as i32),
            Val::I64(h.me().0),
            Val::I64(h.me().1),
        ];
        args.extend(
            f.params[3..f.params.len() - 1]
                .iter()
                .map(|t| Val::zero(*t)),
        );
        args.push(Val::I32(1));
        self.m.call(qualified, &args)
    }

    /// What a task's call gave, as the engine takes it: paused with its frames,
    /// or ended with its `Outcome` (`done` is case 0, `failed(reason)` case 1).
    fn task_answer(&mut self, qualified: &str, out: &[Val]) -> Result<TaskStep, Trap> {
        let resumable = self.mod_.body(qualified).resumable;
        let (status, outcome) = match resumable {
            true => (out[0].i32(), &out[1..]),
            false => (0, out),
        };
        let h = &mut self.m.host;
        match status {
            1 => Ok(TaskStep::Running {
                frames: h.frames_out.drain(..).rev().collect(),
                wake: h.wake.0,
            }),
            0 if outcome[0].i32() == 0 => Ok(TaskStep::Done),
            0 => Ok(TaskStep::Failed(outcome[1].i32() as u16)),
            other => Err(Trap::Host(format!(
                "a task's call answered status {other}: only a stop unwinds it"
            ))),
        }
    }
}
