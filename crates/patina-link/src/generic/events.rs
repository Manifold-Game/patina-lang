//! Events on a generic host: what `emit` raises is heard after the run that raised
//! it, as the language says (D4), by the handlers of every unit that hears it, each
//! in a run of its own.
//!
//! On a host of singletons an event's hearers are every handler of its event in
//! the mod (its own unit's `on bumped`, another's `on counter.bumped`); on a host
//! of instances, those of the units the run's handle carries. An `emit` appends a
//! record to a queue in the module's memory: the event's number, then each value it
//! carries, eight bytes each. When the run's body is done, its export tells the host
//! each record in turn (`guest.mods.raise`): the event's id and its values' wire
//! bytes. The host keeps what it is told until the run it started has ended, then
//! hands each event to each handler that hears it, through the `hear` export
//! ([`Events::hear`]), a run of its own: the mod's own handlers first, in the order
//! the mod declares them, then other mods'. What a handler raises joins the back of
//! the host's queue, so events are heard in the order they were raised. A handler
//! that faults undoes its own run and nothing else: what raised the event is kept,
//! and the event's other handlers still hear it. A run that faults traps, so it
//! raises nothing; a nested run that fails (a call that can fail, which failed)
//! drops what it raised: its begin keeps the queue's length on a stack, and its end,
//! when it failed, cuts the queue back to it (A2).
//!
//! **Which handler.** Each handler of each event has an id of its own
//! ([`super::calls::handler_id`]), which is what `hear` is given. The mod's call
//! table lists them, each under the event it hears ([`hearings`]), and the host's
//! router says from it whom to hand an event ([`super::calls::Router::hearers`]).
//! A host that names no `raise` and `hear` has no way to run a handler of a raise,
//! so the checker refuses one there (P0984).
//!
//! The host's own events (its profile's `surface.events`) join the same queue: its
//! `fire` export ([`Events::fire`]) reads the event's values from the bytes the
//! host gives and queues its record, so its handlers (`on knock(times: int)`) hear
//! it as they hear a raise. A record of an event that paused calls wait for is
//! handed to them too, at the run's end, as its values' wire bytes
//! ([`super::paused::DELIVER`]); each such event has a decoder the wait reads them
//! with ([`Events::decoders`]).
//!
//! **Events between mods.** An event other mods may hear (a `pub` event of a `pub`
//! unit) is told by the same id its own mod's handlers hear it by
//! ([`super::calls::event_id`]: `<mod>::<Unit>.<event>` hashed), whether or not the
//! mod hears it itself. A mod hears another's event only through the host, never
//! inside the run that raised it, as it hears its own.
//!
//! **A trait's events** (`event tipped(by: int)` in `trait Weighs`). An offerer
//! raises one as its own (`emit tipped(by: 2)`), and a handler of it through the
//! trait (`on Weighs.tipped(w, by: int)`) is given the thing that raised it first. In
//! the mod, the handler hears each of its own units that offers the trait raise it,
//! in the mod's order with the event's other handlers, the thing made from the run's
//! handle and the unit's offer ([`super::calls::offer_id`]). Between mods, on a host
//! that carries events, an offerer's raise of an event of a trait other mods name is
//! also told under the trait's id ([`super::calls::trait_event_id`]), its bytes the
//! thing's before the values; a mod that hears the event through the trait hears it
//! by that id, whichever mod raised it, as it hears a dependency's event.
//!
//! **Waits for another mod's event** (`wait belt.carried`, `wait d.Door.opened` of a
//! dependency's unit), on a host that also carries answers between runs
//! (`guest.tasks.signals`). The raising mod can't know which of the mods built
//! against it wait for which of its events, so each event it tells other mods is
//! also sent, with the same bytes, on the key of its carrier and its id
//! ([`patina_ir::carrier_event_key`] of the handle and
//! [`patina_sema::mod_event_name`]'s hash): an answer the host hands to whoever
//! listens, and drops when no one does. A wait for it listens for that key, on its
//! own carrier for a need's event and on the entity's for one on an entity value
//! ([`super::paused`]'s `waits`).

use std::collections::{BTreeMap, BTreeSet};

use patina_backend::BodyRef;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::flat;
use patina_ir::lower::{Lowered, task_rt};
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};
use patina_sema::{HostPrelude, Ty, UnitSig};

use super::marks::Marks;

/// One event the mod's code raises, the host fires, or another mod raises and this
/// one hears.
pub(super) struct Raised {
    /// Its number in the queue's records.
    number: i64,
    /// The id the host is told it by ([`super::calls::event_id`],
    /// [`super::calls::fired_event_id`]). None for another mod's, which this one
    /// never raises.
    id: Option<u64>,
    /// Other mods may hear it by its id.
    told: bool,
    /// The values it carries, and the same flat.
    values: Vec<Ty>,
    flat: Vec<ValTy>,
    /// Each handler of it, in the mod's order.
    heard_by: Vec<Hearer>,
    /// The function that adds its record to the queue.
    queues: String,
    /// The name paused calls wait for it by, and its key (the name's FNV-1a), when
    /// the mod's code waits for it.
    waited: Option<(String, i64)>,
    /// The offer of the unit that raises it ([`super::calls::offer_id`]): what the
    /// thing a trait's handler is given carries. 0 for an event no unit of the mod
    /// raises.
    offer: u64,
    /// The ids it is told to other mods under as a trait's event
    /// ([`super::calls::trait_event_id`]), one for each trait other mods name that
    /// the unit offers and declares it.
    as_traits: Vec<u64>,
}

/// One handler of an event: the id the host runs it by
/// ([`super::calls::handler_id`]), the function it was lowered as, how many of the
/// event's values it takes, and its unit. A handler of a trait's event that hears
/// one of the mod's own units raise it is given the raising thing first (`thing`),
/// made from the run's handle and the unit's offer.
struct Hearer {
    id: u64,
    function: String,
    takes: usize,
    unit: usize,
    thing: bool,
}

impl Raised {
    /// Whether anything hears it: a handler, a paused call, or another mod.
    fn heard(&self) -> bool {
        self.raises() || self.waited.is_some() || !self.as_traits.is_empty()
    }

    /// Whether the host is told it by its id: a handler of the mod's hears it, or
    /// another mod may.
    fn raises(&self) -> bool {
        self.id.is_some() && (self.told || !self.heard_by.is_empty())
    }
}

/// The function that queues the host's event `event`.
fn fire_name(event: &str) -> String {
    format!("patina.generic.fire.{event}")
}

/// The key paused calls wait for an event by: its name's FNV-1a, as lowering
/// keys it, less its top bit, as the task runtime keeps it ([`super::paused`]:
/// a key with the top bit is an answer's).
fn key(name: &str) -> i64 {
    patina_host::fnv1a(name.as_bytes(), patina_host::FNV_OFFSET) as i64 & i64::MAX
}

/// The mod's events, and where their queue is.
pub(super) struct Events {
    /// By the unit that declares it and its name.
    raised: BTreeMap<(String, String), Raised>,
    /// The host's events (`surface.events`), by name.
    fired: BTreeMap<String, Raised>,
    /// The queue's records, how many bytes they take, and how many it has room for.
    queue: GlobalId,
    len: GlobalId,
    cap: GlobalId,
    /// The queue's length at each open nested run's begin.
    nested: Marks,
    /// The host carries events between mods: what other mods may hear is told.
    raise: bool,
    /// The events the mod's code waits for on another carrier, by the key a pause
    /// is given ([`Events::carrier_waits`]): each one a run raises is also sent on
    /// its carrier's key, for the pauses on other carriers that listen for it.
    carrier_keys: BTreeSet<i64>,
    /// The host carries answers too: each event told to other mods is also sent on
    /// its carrier's key, for the mods that wait for it.
    tell_waiters: bool,
    /// The dependencies' events the mod's code waits for (the module docs).
    mod_waits: Vec<ModWait>,
    /// The mod's things are wide ([`patina_ir::lower::wide_things`]): the thing a
    /// trait's handler is given, and the bytes it crosses as, are made so.
    wide: bool,
}

/// A dependency's event the mod's code waits for: the name it crosses between mods
/// under ([`patina_sema::mod_event_name`]), which its decoder is named after, and
/// the values it carries.
struct ModWait {
    name: String,
    values: Vec<Ty>,
}

/// `patina.generic.raise(event i64, handle i64, bytes i32, len i32)`: an event told
/// to the host (`guest.mods.raise`) with its values' wire bytes.
pub(super) const RAISE: &str = "patina.generic.raise";

/// What a mod's events are made from beside its own units: the dependencies' units
/// whose events it may hear, and whether the host carries events between mods.
pub struct EventsBetween<'a> {
    /// The mod's id: what its events' ids name it by.
    pub mod_id: &'a str,
    /// The dependencies' units (`LinkInput::foreign`).
    pub foreign: &'a [UnitSig],
    /// The host names `guest.mods.raise` and `hear`.
    pub carried: bool,
    /// The host carries answers between runs (`guest.tasks.signals`): with
    /// `carried`, a mod waits for another mod's event.
    pub signals: bool,
    /// The mod's things are wide ([`patina_ir::lower::wide_things`]).
    pub wide: bool,
}

/// A body's own id: the third of its handler prefix's values
/// ([`patina_ir::lower::HANDLER_PREFIX`]), which a wait on its own carrier's event
/// names.
const SELF_ID: Local = Local(2);

/// A nested run's begin: keeps the queue's length.
const RUN_BEGIN: &str = "patina.generic.run_begin";
/// A nested run's end, `(ok)`: when it failed, the queue is cut back to its begin.
const RUN_END: &str = "patina.generic.run_end";

/// The function an `emit` of `unit`'s `event` becomes: it adds the event's record.
fn emit_name(unit: &str, event: &str) -> String {
    format!("patina.generic.emit.{unit}.{event}")
}

/// One slot of a record.
const SLOT: u32 = 8;

fn mem(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        ValTy::I64 => MemTy::I64,
        // An `f32` is never a value a body carries.
        ValTy::F64 | ValTy::F32 => MemTy::F64,
    }
}

impl Events {
    /// Every event the mod's units declare and the host fires, each with the
    /// handlers of `bodies` that hear it, and whether the mod's code (in `m`, its
    /// bodies added) waits for it.
    pub(super) fn of(
        m: &mut Module,
        units: &[UnitSig],
        bodies: &[(usize, BodyRef, &Lowered)],
        prelude: &HostPrelude,
        between: &EventsBetween<'_>,
    ) -> Events {
        let waited: BTreeSet<String> = crate::scan::called_with_prefix(m, task_rt::EVENT_TAKE)
            .into_iter()
            .collect();
        let wait = |name: String| waited.contains(&name).then(|| (name.clone(), key(&name)));
        let mut raised = BTreeMap::new();
        let mut number = 0;
        for c in units {
            for e in &c.events {
                let values: Vec<Ty> = e.params.iter().map(|(_, t)| *t).collect();
                raised.insert(
                    (c.name.clone(), e.name.clone()),
                    Raised {
                        number,
                        id: Some(super::calls::event_id(between.mod_id, &c.name, &e.name)),
                        told: between.carried && told(c, e),
                        flat: values.iter().flat_map(|t| flat(*t)).collect(),
                        values,
                        heard_by: Vec::new(),
                        queues: emit_name(&c.name, &e.name),
                        waited: wait(patina_sema::raise_name(prelude, &c.name, &e.name)),
                        offer: super::calls::offer_id(prelude, between.mod_id, &c.name),
                        as_traits: told_as_traits(prelude, c, e, between),
                    },
                );
                number += 1;
            }
        }
        // A trait's event the mod hears through the trait, raised by another mod's
        // offerer: queued as a dependency's is, the raising thing its first value.
        for (t, e) in trait_heard(units, prelude, between) {
            let mut values = vec![Ty::Thing(t)];
            values.extend(e.params.iter().map(|(_, ty)| *ty));
            let name = &prelude.traits[t as usize].name;
            raised.insert(
                (patina_sema::items::trait_owner(name), e.name.clone()),
                Raised {
                    number,
                    id: None,
                    told: false,
                    flat: patina_ir::lower::with_thing_width(between.wide, || {
                        values.iter().flat_map(|t| flat(*t)).collect()
                    }),
                    values,
                    heard_by: Vec::new(),
                    queues: emit_name(&format!("trait.{name}"), &e.name),
                    waited: None,
                    offer: 0,
                    as_traits: Vec::new(),
                },
            );
            number += 1;
        }
        // Another mod's events the mod hears, each queued as its own are.
        let heard_events = foreign_heard(units, between);
        for (c, e) in heard_events {
            let values: Vec<Ty> = e.params.iter().map(|(_, t)| *t).collect();
            raised.insert(
                (c.name.clone(), e.name.clone()),
                Raised {
                    number,
                    id: None,
                    told: false,
                    flat: values.iter().flat_map(|t| flat(*t)).collect(),
                    values,
                    heard_by: Vec::new(),
                    queues: emit_name(&c.name, &e.name),
                    waited: None,
                    offer: 0,
                    as_traits: Vec::new(),
                },
            );
            number += 1;
        }
        let mut fired = BTreeMap::new();
        for name in prelude.surface.events.keys() {
            let Some(e) = prelude.event(name) else {
                continue;
            };
            let values: Vec<Ty> = e.params.iter().map(|p| p.ty).collect();
            fired.insert(
                name.clone(),
                Raised {
                    number,
                    id: Some(super::calls::fired_event_id(name)),
                    told: false,
                    flat: values.iter().flat_map(|t| flat(*t)).collect(),
                    values,
                    heard_by: Vec::new(),
                    queues: fire_name(name),
                    waited: wait(patina_sema::host_event_name(name)),
                    offer: 0,
                    as_traits: Vec::new(),
                },
            );
            number += 1;
        }
        // Each handler of an event, in the mod's order: its unit's, then its own.
        let functions: BTreeMap<(usize, usize), &Function> = (bodies.iter())
            .filter_map(|(ci, body, lowered)| match body {
                BodyRef::Handler(hi) => Some(((*ci, *hi), &lowered.function)),
                _ => None,
            })
            .collect();
        let thing_width =
            patina_ir::lower::with_thing_width(between.wide, || flat(Ty::Thing(0)).len());
        for h in hearings(prelude, units, between) {
            let Some(f) = functions.get(&(h.unit, h.handler)) else {
                continue;
            };
            let heard = match &h.of {
                HeardOf::Own { unit, event } | HeardOf::Dependency { unit, event, .. } => {
                    raised.get_mut(&(unit.clone(), event.clone()))
                }
                HeardOf::Trait { of, event } => {
                    let owner = patina_sema::items::trait_owner(&prelude.traits[*of as usize].name);
                    raised.get_mut(&(owner, event.clone()))
                }
                HeardOf::Fired(name) => fired.get_mut(name),
            };
            let Some(heard) = heard else {
                continue;
            };
            let takes = f
                .params
                .len()
                .saturating_sub(patina_ir::lower::HANDLER_PREFIX.len());
            let thing = h.thing && takes > 0;
            let takes = match h.thing {
                true => takes.saturating_sub(thing_width),
                false => takes,
            };
            heard.heard_by.push(Hearer {
                id: h.id,
                function: f.name.clone(),
                takes: takes.min(heard.flat.len()),
                unit: h.unit,
                thing,
            });
        }
        let mod_waits = mod_waits(between, &waited);
        Events {
            raised,
            fired,
            queue: m.global(0),
            len: m.global(0),
            cap: m.global(0),
            nested: Marks::new(m),
            raise: between.carried,
            carrier_keys: BTreeSet::new(),
            tell_waiters: between.carried && between.signals,
            mod_waits,
            wide: between.wide,
        }
    }

    /// The keys of the dependencies' events the mod's code waits for, as a pause is
    /// given them ([`patina_ir::lower`]'s event key: the name's FNV-1a): each listens
    /// on its carrier's key instead ([`super::paused`]'s `waits`).
    pub(super) fn mod_wait_keys(&self) -> Vec<i64> {
        (self.mod_waits.iter())
            .map(|w| patina_host::fnv1a(w.name.as_bytes(), patina_host::FNV_OFFSET) as i64)
            .collect()
    }

    /// Whether a run sends an event on its carrier's key for other mods' waits:
    /// the mod tells other mods an event, on a host that carries answers.
    pub(super) fn tells_waiters(&self) -> bool {
        self.tell_waiters && self.raised.values().any(|r| r.told)
    }

    /// The events of the mod's own units that its code (in `m`) waits for about an
    /// entity that may be another carrier ([`task_rt::ON_EVENT`] given an entity
    /// that isn't the body's own id), each by the key a pause is given: what a host
    /// that keeps instances and carries answers wakes with a signal
    /// ([`super::paused`]'s `waits`). Kept, so each raise of one sends that signal.
    pub(super) fn carrier_waits(&mut self, m: &Module) -> Vec<i64> {
        let own: BTreeSet<i64> = (self.raised.values())
            .filter_map(|r| r.waited.as_ref().map(|(_, k)| *k))
            .collect();
        let mut found = BTreeSet::new();
        for f in &m.functions {
            crate::scan::each_inst(&f.body, &mut |i| {
                if let Inst::Call {
                    callee: Callee::Func(name),
                    args,
                    ..
                } = i
                    && name == task_rt::ON_EVENT
                    && let [entity, Operand::I64(k)] = args.as_slice()
                    && *entity != Operand::Local(SELF_ID)
                    && own.contains(&(k & i64::MAX))
                {
                    found.insert(*k);
                }
            });
        }
        self.carrier_keys = found.clone();
        found.into_iter().collect()
    }

    /// Whether anything raises or hears an event: when nothing does, a nested
    /// run's begin and end have nothing to mark.
    fn any(&self) -> bool {
        !self.raised.is_empty()
    }

    /// Every event the queue may hold: the mod's, then the host's.
    fn all(&self) -> impl Iterator<Item = &Raised> {
        (self.raised.values().chain(self.fired.values())).filter(|r| r.id.is_some())
    }

    /// Whether every handler of an event can be run: the host names `guest.mods.raise`
    /// and `hear`, or the mod hears nothing. The checker refuses a handler where it
    /// can't (P0984).
    pub(super) fn can_be_heard(&self) -> bool {
        self.raise
            || (self.raised.values().chain(self.fired.values())).all(|r| r.heard_by.is_empty())
    }

    /// The queue's length (in bytes), when the mod's code waits for an event, or
    /// for an answer another run sends (`answers`): a paused call keeps it, and
    /// hears only the events queued after ([`super::paused`]), and its record keeps
    /// the keys it waits for either way.
    pub(super) fn waited_len(&self, answers: bool) -> Option<GlobalId> {
        (answers || self.all().any(|r| r.waited.is_some())).then_some(self.len)
    }

    /// A nested run's begin or end, rewritten into what marks the queue: a call of
    /// [`RUN_BEGIN`] or [`RUN_END`], or nothing when the mod has no events.
    pub(super) fn nested(&self, i: Inst, out: &mut Vec<Inst>) {
        if !self.any() {
            return;
        }
        let (name, args) = match i {
            Inst::RunBegin => (RUN_BEGIN, vec![]),
            Inst::RunEnd { ok } => (RUN_END, vec![ok]),
            other => {
                out.push(other);
                return;
            }
        };
        out.push(Inst::Call {
            callee: Callee::Func(name.into()),
            args,
            results: vec![],
        });
    }

    /// The functions [`Events::nested`] calls, when the mod has events.
    pub(super) fn nested_fns(&self) -> Vec<Function> {
        if !self.any() {
            return Vec::new();
        }
        vec![
            self.nested.begin_fn(RUN_BEGIN, self.len),
            self.nested.end_fn(RUN_END, self.len, |_, _| {}, |_, _| {}),
        ]
    }

    /// An `emit`, rewritten into a call of the function that queues its record.
    pub(super) fn emit(&self, unit: &str, event: &str, args: Vec<Operand>) -> Inst {
        Inst::Call {
            callee: Callee::Func(emit_name(unit, event)),
            args,
            results: vec![],
        }
    }

    /// The functions [`Events::emit`] and [`Events::fire`] call: one for each
    /// event, which adds its record to the queue, making room when it is full.
    pub(super) fn emit_fns(&self) -> Vec<Function> {
        let mut out = Vec::new();
        for r in self.all() {
            let mut b = FnBuilder::new(r.queues.clone(), r.flat.clone(), vec![]);
            let size = SLOT as i32 * (1 + r.flat.len() as i32);
            let need = b.bin32(BinOp::Add, Operand::Global(self.len), i32c(size));
            let full = b.bin32(BinOp::GtS, l(need), Operand::Global(self.cap));
            b.if_(l(full), |b| {
                let twice = b.bin32(BinOp::Mul, Operand::Global(self.cap), i32c(2));
                let cap = b.bin32(BinOp::Add, l(twice), i32c(size * 8));
                let p = b.call_fn(runtime::ALLOC, vec![l(cap), i32c(8)], &[ValTy::I32])[0];
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: Operand::Global(self.queue),
                    len: Operand::Global(self.len),
                });
                b.emit(Inst::SetGlobal(self.queue, l(p)));
                b.emit(Inst::SetGlobal(self.cap, l(cap)));
            });
            let at = b.bin32(
                BinOp::Add,
                Operand::Global(self.queue),
                Operand::Global(self.len),
            );
            b.store(MemTy::I64, l(at), 0, i64c(r.number));
            for (k, t) in r.flat.iter().enumerate() {
                let v = l(b.param(k));
                b.store(mem(*t), l(at), SLOT * (k as u32 + 1), v);
            }
            b.emit(Inst::SetGlobal(self.len, l(need)));
            out.push(b.finish());
        }
        out
    }

    /// At a run's start: an empty queue, with no memory yet. What an earlier run
    /// left (its memory was reset, or it trapped) is gone.
    pub(super) fn clear(&self, b: &mut FnBuilder) {
        for g in [self.queue, self.len, self.cap] {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
        self.nested.clear(b);
    }

    /// After an export's body: each of the queue's records told to the host in order,
    /// for the handlers that hear it, about `handle`, and handed to the paused calls
    /// that wait for it; then the queue emptied.
    pub(super) fn tell_all(&self, b: &mut FnBuilder, handle: &Operand) {
        patina_ir::lower::with_thing_width(self.wide, || self.tell_all_in(b, handle));
    }

    /// [`Events::tell_all`], its things as wide as the mod's.
    fn tell_all_in(&self, b: &mut FnBuilder, handle: &Operand) {
        if !self.all().any(Raised::heard) {
            // Raised or not, nothing hears them.
            b.emit(Inst::SetGlobal(self.len, i32c(0)));
            return;
        }
        let i = b.local(ValTy::I32);
        b.assign(i, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), Operand::Global(self.len));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Add, Operand::Global(self.queue), l(i));
            let number = b.load(MemTy::I64, l(at), 0);
            // Every event's record, heard or not: one nothing hears is passed over, as
            // a record the loop knows no event of would be the queue written past.
            for r in self.all() {
                let is = b.bin64(BinOp::Eq, l(number), i64c(r.number));
                b.if_(l(is), |b| {
                    let vals: Vec<Local> = r
                        .flat
                        .iter()
                        .enumerate()
                        .map(|(k, t)| b.load(mem(*t), l(at), SLOT * (k as u32 + 1)))
                        .collect();
                    let id = r.id.filter(|_| self.raise && r.raises());
                    let bytes = (r.waited.is_some() || id.is_some())
                        .then(|| wire_bytes(b, &r.values, &vals));
                    if let (Some(id), Some((bytes, len))) = (id, bytes) {
                        b.call_fn(
                            RAISE,
                            vec![i64c(id as i64), handle.clone(), l(bytes), l(len)],
                            &[],
                        );
                    }
                    if let (Some((_, key)), Some((bytes, len))) = (&r.waited, bytes) {
                        b.call_fn(
                            super::paused::DELIVER,
                            vec![i64c(*key), l(i), l(bytes), l(len)],
                            &[],
                        );
                    }
                    let across = r
                        .waited
                        .as_ref()
                        .filter(|(_, k)| self.carrier_keys.iter().any(|c| c & i64::MAX == *k));
                    if let (Some((_, key)), Some((bytes, len))) = (across, bytes) {
                        let to = b.call_fn(
                            super::paused::CARRIER_KEY,
                            vec![handle.clone(), i64c(*key)],
                            &[ValTy::I64],
                        )[0];
                        b.call_fn(super::calls::SIGNAL, vec![l(to), l(bytes), l(len)], &[]);
                    }
                    // Told as a trait's event: the thing's bytes, then the values'.
                    if self.raise && !r.as_traits.is_empty() {
                        let mut values = vec![Ty::Thing(0)];
                        values.extend(r.values.iter().copied());
                        let mut flat_vals = thing_of(b, handle, r.offer, self.wide);
                        flat_vals.extend(vals.iter().copied());
                        let (bytes, len) = wire_bytes(b, &values, &flat_vals);
                        for id in &r.as_traits {
                            b.call_fn(
                                RAISE,
                                vec![i64c(*id as i64), handle.clone(), l(bytes), l(len)],
                                &[],
                            );
                        }
                    }
                    // And on its carrier's key, for other mods' waits: the id is the
                    // hash of the name they wait for it by.
                    if let (Some(id), Some((bytes, len))) = (id, bytes)
                        && r.told
                        && self.tell_waiters
                    {
                        let to = b.call_fn(
                            super::paused::CARRIER_KEY,
                            vec![handle.clone(), i64c(id as i64)],
                            &[ValTy::I64],
                        )[0];
                        b.call_fn(super::calls::SIGNAL, vec![l(to), l(bytes), l(len)], &[]);
                    }
                    let size = SLOT as i32 * (1 + r.flat.len() as i32);
                    b.assign(
                        i,
                        patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(size)),
                    );
                    b.emit(Inst::Br(1));
                });
            }
            // A record of no event: the queue was written past.
            b.emit(Inst::Trap);
        });
        b.emit(Inst::SetGlobal(self.len, i32c(0)));
    }
}

impl Events {
    /// In the `fire` export, between a run's start and its end: the host's event
    /// named by the text at `name` (`len` bytes), its values read from the
    /// `payload` bytes as [`super::Payload`] writes them, queued for its hearers.
    /// A name the host fires none of, or one nothing hears, does nothing.
    pub(super) fn fire(&self, b: &mut FnBuilder, m: &mut Module, name: [Local; 2], payload: Local) {
        for (event, r) in self.fired.iter().filter(|(_, r)| r.heard()) {
            let d = m.data(event.as_bytes().to_vec());
            let is = b.call_fn(
                runtime::STR_EQ,
                vec![
                    l(name[0]),
                    l(name[1]),
                    Operand::Data(d),
                    i32c(event.len() as i32),
                ],
                &[ValTy::I32],
            )[0];
            b.if_(l(is), |b| {
                let p = b.set(ValTy::I32, Expr::Op(l(payload)));
                let outs: Vec<Local> = r.flat.iter().map(|t| b.local(*t)).collect();
                let mut k = 0;
                for t in &r.values {
                    crate::wire::decode(b, *t, &outs, &mut k, p);
                }
                b.call_fn(&r.queues, outs.iter().map(|o| l(*o)).collect(), &[]);
            });
        }
    }

    /// In the `hear` export, between a run's start and its end: the handler of id `id`
    /// run about the run's handle with the unit frames, its event's values read from the
    /// `payload` bytes (patina-wire 1). `carried`, for a host of instances, says which
    /// units the handle carries: only theirs hear. An id of no handler of the mod's
    /// does nothing.
    pub(super) fn hear(
        &self,
        b: &mut FnBuilder,
        (ctx, handle): (Operand, &Operand),
        (id, payload): (Local, Local),
        carried: Option<&BTreeMap<usize, Local>>,
    ) {
        patina_ir::lower::with_thing_width(self.wide, || {
            for r in self.raised.values().chain(self.fired.values()) {
                for h in &r.heard_by {
                    let is = b.bin64(BinOp::Eq, l(id), i64c(h.id as i64));
                    b.if_(l(is), |b| {
                        let run = |b: &mut FnBuilder| {
                            self.run_handler(b, r, h, (&ctx, handle), payload);
                        };
                        match carried {
                            None => run(b),
                            Some(carried) => {
                                if let Some(k) = carried.get(&h.unit) {
                                    b.if_(l(*k), run);
                                }
                            }
                        }
                    });
                }
            }
        });
    }

    /// Handler `h` of event `r` called, with the values `payload` holds.
    fn run_handler(
        &self,
        b: &mut FnBuilder,
        r: &Raised,
        h: &Hearer,
        (ctx, handle): (&Operand, &Operand),
        payload: Local,
    ) {
        let p = b.set(ValTy::I32, Expr::Op(l(payload)));
        let vals: Vec<Local> = r.flat.iter().map(|t| b.local(*t)).collect();
        let mut k = 0;
        for t in &r.values {
            crate::wire::decode(b, *t, &vals, &mut k, p);
        }
        let mut args = vec![ctx.clone(), handle.clone(), handle.clone()];
        if h.thing {
            let thing = thing_of(b, handle, r.offer, self.wide);
            args.extend(thing.iter().map(|v| l(*v)));
        }
        args.extend(vals[..h.takes].iter().map(|v| l(*v)));
        b.call_fn(&h.function, args, &[]);
    }

    /// The decoder of each event the mod's code waits for
    /// ([`task_rt::EVENT_TAKE`], by its name after it): its values read from the
    /// bytes a paused call was woken with.
    pub(super) fn decoders(&self) -> Vec<Function> {
        self.all()
            .filter_map(|r| r.waited.as_ref().map(|(name, _)| decoder(name, &r.values)))
            .chain(self.mod_waits.iter().map(|w| decoder(&w.name, &w.values)))
            .collect()
    }
}

/// The lines of a mod's call table its events make
/// ([`super::calls::CallTable`]) on a host that carries events between mods: each
/// of `units`' events it tells other mods, with its values' signature, and each
/// handler of an event, its own, the host's or another mod's ([`hearings`]). A host links nothing else to know them, so a host that
/// runs a mod's code some other way (an interpreter) makes the same table.
pub fn event_table_lines(
    prelude: &HostPrelude,
    units: &[UnitSig],
    between: &EventsBetween<'_>,
) -> EventLines {
    let signature = |e: &patina_sema::items::EventDecl| {
        let values: Vec<Ty> = e.params.iter().map(|(_, t)| *t).collect();
        super::calls::event_signature(prelude, &e.name, &values)
    };
    let mut raises = Vec::new();
    for c in units {
        for e in c.events.iter().filter(|e| between.carried && told(c, e)) {
            raises.push(super::calls::Raises {
                event: super::calls::event_id(between.mod_id, &c.name, &e.name),
                signature: signature(e),
                name: format!("{}::{}.{}", between.mod_id, c.name, e.name),
                of_trait: false,
            });
        }
        for e in &c.events {
            for id in told_as_traits(prelude, c, e, between) {
                raises.push(super::calls::Raises {
                    event: id,
                    signature: signature(e),
                    name: format!("{}::{}.{}", between.mod_id, c.name, e.name),
                    of_trait: true,
                });
            }
        }
    }
    let mut hears = Vec::new();
    let mut own = Vec::new();
    for h in hearings(prelude, units, between) {
        let handler = &units[h.unit].handlers[h.handler];
        let by = handler.qualified.clone();
        match &h.of {
            HeardOf::Own { unit, event } => own.push(super::calls::HearsOwn {
                event: super::calls::event_id(between.mod_id, unit, event),
                handler: h.id,
                by,
                name: format!("{}::{unit}.{event}", between.mod_id),
            }),
            HeardOf::Fired(name) => own.push(super::calls::HearsOwn {
                event: super::calls::fired_event_id(name),
                handler: h.id,
                by,
                name: patina_sema::host_event_name(name),
            }),
            HeardOf::Dependency {
                module,
                unit,
                event,
            } => {
                let e = (between.foreign.iter())
                    .filter(|c| c.name == *unit)
                    .find_map(|c| c.events.iter().find(|e| e.name == *event));
                let Some(e) = e else { continue };
                hears.push(super::calls::Hears {
                    name: format!("{module}::{}.{event}", own_name(unit)),
                    event: super::calls::event_id(module, own_name(unit), event),
                    module: module.clone(),
                    signature: signature(e),
                    of_trait: false,
                    handler: h.id,
                    by,
                });
            }
            HeardOf::Trait { of, event } => {
                let tr = &prelude.traits[*of as usize];
                let Some(e) = tr.events.iter().find(|e| e.name == *event) else {
                    continue;
                };
                hears.push(super::calls::Hears {
                    module: prelude.mod_of(&tr.name).to_string(),
                    event: super::calls::trait_event_id(super::calls::find_id(prelude, *of), event),
                    signature: signature_of(prelude, event, &e.params),
                    name: format!("{}.{event}", super::calls::trait_key(prelude, *of)),
                    of_trait: true,
                    handler: h.id,
                    by,
                });
            }
        }
    }
    EventLines { raises, own, hears }
}

/// The lines [`event_table_lines`] makes, by the [`super::calls::CallTable`]'s fields.
pub struct EventLines {
    pub raises: Vec<super::calls::Raises>,
    pub own: Vec<super::calls::HearsOwn>,
    pub hears: Vec<super::calls::Hears>,
}

/// An event a handler hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeardOf {
    /// One a unit of the mod's own raises.
    Own { unit: String, event: String },
    /// One the host fires (`surface.events`).
    Fired(String),
    /// A dependency's unit's: the mod, the unit as the mod's code names it, and the
    /// event.
    Dependency {
        module: String,
        unit: String,
        event: String,
    },
    /// A trait's, raised by an offerer in another mod.
    Trait { of: u16, event: String },
}

/// One event one handler of the mod's hears, and the id the host runs it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hearing {
    /// The handler's unit, and its place among the unit's handlers.
    pub unit: usize,
    pub handler: usize,
    /// [`super::calls::handler_id`].
    pub id: u64,
    pub of: HeardOf,
    /// It hears one of the mod's own units raise a trait's event, so it is given the
    /// raising thing before the event's values.
    pub thing: bool,
}

/// Every event each handler of the mod's own `units` hears, in the mod's order: its
/// units', then each unit's handlers. A handler of a trait's event hears each of the
/// mod's own offerers raise it, and, on a host that carries events, other mods'. What a
/// host that runs a mod's code some other way (an interpreter) reads too, so every
/// host runs the same handlers in the same order.
pub fn hearings(
    prelude: &HostPrelude,
    units: &[UnitSig],
    between: &EventsBetween<'_>,
) -> Vec<Hearing> {
    let raises = |c: &UnitSig, event: &str| c.events.iter().any(|e| e.name == event);
    let mut out = Vec::new();
    for (ci, c) in units.iter().enumerate() {
        for (hi, h) in c.handlers.iter().enumerate() {
            let mut hears = |of: HeardOf, event: u64, thing: bool| {
                out.push(Hearing {
                    unit: ci,
                    handler: hi,
                    id: super::calls::handler_id(between.mod_id, (&h.qualified, hi), event),
                    of,
                    thing,
                });
            };
            let own = |unit: &str, event: &str| super::calls::event_id(between.mod_id, unit, event);
            let Some((owner, event)) = &h.script else {
                // A handler of an event the host fires.
                let fires = h.every.is_none()
                    && h.source.is_none()
                    && h.action.is_none()
                    && prelude.surface.events.contains_key(&h.event)
                    && prelude.event(&h.event).is_some();
                if fires {
                    let id = super::calls::fired_event_id(&h.event);
                    hears(HeardOf::Fired(h.event.clone()), id, false);
                }
                continue;
            };
            let event = event.clone();
            if let Some(name) = patina_sema::items::owner_trait(owner) {
                let Some(of) = prelude.trait_named(name) else {
                    continue;
                };
                let offers = |c: &&UnitSig| c.offers.iter().any(|(o, _)| *o == of);
                for c in units.iter().filter(offers).filter(|c| raises(c, &event)) {
                    let (unit, id) = (c.name.clone(), own(&c.name, &event));
                    let event = event.clone();
                    hears(HeardOf::Own { unit, event }, id, true);
                }
                let declared = &prelude.traits[of as usize].events;
                if between.carried
                    && trait_crosses(prelude, of)
                    && declared.iter().any(|e| e.name == event)
                {
                    let find = super::calls::find_id(prelude, of);
                    let id = super::calls::trait_event_id(find, &event);
                    hears(HeardOf::Trait { of, event }, id, false);
                }
                continue;
            }
            let unit = owner.clone();
            if units.iter().any(|c| c.name == unit && raises(c, &event)) {
                let id = own(&unit, &event);
                hears(HeardOf::Own { unit, event }, id, false);
            } else if between.carried
                && let Some(c) = (between.foreign.iter())
                    .find(|c| c.is_attached() && c.name == unit && raises(c, &event))
            {
                let module = c.foreign.clone().unwrap_or_default();
                let id = super::calls::event_id(&module, own_name(&unit), &event);
                let of = HeardOf::Dependency {
                    module,
                    unit,
                    event,
                };
                hears(of, id, false);
            }
        }
    }
    out
}

/// [`super::calls::event_signature`] of an event named `name` carrying `params`.
fn signature_of(prelude: &HostPrelude, name: &str, params: &[(String, Ty)]) -> u64 {
    let values: Vec<Ty> = params.iter().map(|(_, t)| *t).collect();
    super::calls::event_signature(prelude, name, &values)
}

/// Whether other mods may name trait `t`: `pub`, or a dependency's.
fn trait_crosses(prelude: &HostPrelude, t: u16) -> bool {
    let tr = &prelude.traits[t as usize];
    tr.public || prelude.is_foreign(&tr.name)
}

/// The ids event `e` of unit `c` is told under as a trait's
/// ([`super::calls::trait_event_id`]), when the host carries events between mods:
/// one for each trait other mods name that `c` offers and that declares `e`.
fn told_as_traits(
    prelude: &HostPrelude,
    c: &UnitSig,
    e: &patina_sema::items::EventDecl,
    between: &EventsBetween<'_>,
) -> Vec<u64> {
    if !between.carried || !c.is_attached() || c.foreign.is_some() {
        return Vec::new();
    }
    c.offers
        .iter()
        .map(|(t, _)| *t)
        .filter(|t| trait_crosses(prelude, *t))
        .filter(|t| (prelude.traits[*t as usize].events.iter()).any(|te| te.name == e.name))
        .map(|t| super::calls::trait_event_id(super::calls::find_id(prelude, t), &e.name))
        .collect()
}

/// Each event of a trait other mods name that a handler of the mod's own units
/// hears through the trait (`on Weighs.tipped`), once each, when the host carries
/// events between mods: what another mod's offerer raises, heard by the trait's id.
fn trait_heard<'p>(
    units: &[UnitSig],
    prelude: &'p HostPrelude,
    between: &EventsBetween<'_>,
) -> Vec<(u16, &'p patina_sema::prelude::TraitEvent)> {
    if !between.carried {
        return Vec::new();
    }
    let mut out: Vec<(u16, &patina_sema::prelude::TraitEvent)> = Vec::new();
    for h in units.iter().flat_map(|c| &c.handlers) {
        let Some((owner, ev)) = &h.script else {
            continue;
        };
        let Some(t) = patina_sema::items::owner_trait(owner).and_then(|n| prelude.trait_named(n))
        else {
            continue;
        };
        if !trait_crosses(prelude, t) || out.iter().any(|(x, e)| *x == t && e.name == *ev) {
            continue;
        }
        if let Some(e) = prelude.traits[t as usize]
            .events
            .iter()
            .find(|e| e.name == *ev)
        {
            out.push((t, e));
        }
    }
    out
}

/// The thing a unit of the mod with offer `offer` is, on `handle`, as lowering lays
/// a thing out ([`patina_ir::lower::wide_things`]): narrow, its handle, its lasting id
/// (a generic host's handle is its lasting id) and its offer; wide, its handle, its
/// offer and its lasting form, then three values left 0.
fn thing_of(b: &mut FnBuilder, handle: &Operand, offer: u64, wide: bool) -> Vec<Local> {
    let offer = i64c(offer as i64);
    let values = match wide {
        false => vec![handle.clone(), handle.clone(), offer],
        true => vec![
            handle.clone(),
            offer,
            handle.clone(),
            i64c(0),
            i64c(0),
            i64c(0),
        ],
    };
    values
        .into_iter()
        .map(|v| b.set(ValTy::I64, Expr::Op(v)))
        .collect()
}

/// Whether other mods may hear event `e` of unit `c`: a `pub` event of a `pub`
/// attached unit.
fn told(c: &UnitSig, e: &patina_sema::items::EventDecl) -> bool {
    c.public && e.public && c.is_attached()
}

/// Each event of a dependency's unit (in `units`, those with a mod) that a
/// handler of the mod's own units hears, when the host carries events between mods.
fn foreign_heard<'u>(
    units: &'u [UnitSig],
    between: &EventsBetween<'u>,
) -> Vec<(&'u UnitSig, &'u patina_sema::items::EventDecl)> {
    if !between.carried {
        return Vec::new();
    }
    let heard: BTreeSet<(&str, &str)> = units
        .iter()
        .flat_map(|c| &c.handlers)
        .filter_map(|h| h.script.as_ref())
        .map(|(u, e)| (u.as_str(), e.as_str()))
        .collect();
    let mut out = Vec::new();
    for c in between.foreign.iter().filter(|c| c.is_attached()) {
        for e in &c.events {
            if heard.contains(&(c.name.as_str(), e.name.as_str())) {
                out.push((c, e));
            }
        }
    }
    out
}

/// Each event of a dependency's unit that the mod's code waits for (`waited`, the
/// names its waits read values by), on a host that carries it.
fn mod_waits(between: &EventsBetween<'_>, waited: &BTreeSet<String>) -> Vec<ModWait> {
    if !(between.carried && between.signals) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for c in between.foreign.iter().filter(|c| c.is_attached()) {
        let module = c.foreign.as_deref().unwrap_or_default();
        for e in &c.events {
            let name = patina_sema::mod_event_name(module, &c.name, &e.name);
            if waited.contains(&name) {
                let values = e.params.iter().map(|(_, t)| *t).collect();
                out.push(ModWait { name, values });
            }
        }
    }
    out
}

/// A dependency's unit's name in its own mod: `Belt` of `belts.Belt`, the name a
/// dependent holds it under when two mods' units share one.
pub(super) fn own_name(held: &str) -> &str {
    held.rsplit('.').next().unwrap_or(held)
}

/// The decoder of the event paused calls wait for by `name`, whose values are of
/// `values` ([`task_rt::EVENT_TAKE`]).
fn decoder(name: &str, values: &[Ty]) -> Function {
    let flat: Vec<ValTy> = values.iter().flat_map(|t| flat(*t)).collect();
    let mut results = vec![ValTy::I32];
    results.extend(flat.iter().copied());
    let mut b = FnBuilder::new(
        format!("{}{name}", task_rt::EVENT_TAKE),
        vec![ValTy::I32, ValTy::I32],
        results,
    );
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let outs: Vec<Local> = flat.iter().map(|t| b.local(*t)).collect();
    let mut k = 0;
    for t in values {
        crate::wire::decode(&mut b, *t, &outs, &mut k, p);
    }
    let mut rets = vec![i32c(1)];
    rets.extend(outs.into_iter().map(l));
    b.ret(rets);
    b.finish()
}

/// The decoders of the events the code of `m` waits for, as a generic link adds
/// them ([`task_rt::EVENT_TAKE`]): what a host that runs a mod's PIR itself adds
/// to the module (the toy's interpreter tier), so a wait reads an event's values
/// as the built module does. `units` are the mod's, `foreign` its dependencies'
/// (whose events it may wait for), and `prelude` the host's.
pub fn event_decoders(
    m: &Module,
    units: &[UnitSig],
    foreign: &[UnitSig],
    prelude: &HostPrelude,
) -> Vec<Function> {
    let mut out = Vec::new();
    for name in crate::scan::called_with_prefix(m, task_rt::EVENT_TAKE) {
        let own = units.iter().find_map(|c| {
            c.events
                .iter()
                .find(|e| patina_sema::raise_name(prelude, &c.name, &e.name) == name)
                .map(|e| e.params.iter().map(|(_, t)| *t).collect::<Vec<Ty>>())
        });
        let across = foreign.iter().find_map(|c| {
            let module = c.foreign.as_deref()?;
            c.events
                .iter()
                .find(|e| patina_sema::mod_event_name(module, &c.name, &e.name) == name)
                .map(|e| e.params.iter().map(|(_, t)| *t).collect::<Vec<Ty>>())
        });
        let raise = own.or(across);
        let fired = prelude
            .surface
            .events
            .keys()
            .find(|e| patina_sema::host_event_name(e) == name)
            .and_then(|e| prelude.event(e))
            .map(|e| e.params.iter().map(|p| p.ty).collect());
        if let Some(values) = raise.or(fired) {
            out.push(decoder(&name, &values));
        }
    }
    out
}

/// An event's values (`vals`, flat) as wire bytes, in the run's heap: where, and
/// how many.
fn wire_bytes(b: &mut FnBuilder, values: &[Ty], vals: &[Local]) -> (Local, Local) {
    let mut extra = Vec::new();
    let mut fixed = 0;
    let mut k = 0;
    for t in values {
        fixed += crate::wire::sized(b, *t, vals, &mut k, &mut extra);
    }
    let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
    for x in extra {
        b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(x)));
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let q = b.set(ValTy::I32, Expr::Op(l(buf)));
    let mut k = 0;
    for t in values {
        crate::wire::encode(b, *t, vals, &mut k, q);
    }
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    (buf, len)
}
